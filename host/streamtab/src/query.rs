//! Queries over a streaming table: a filter, aggregates, a group-by, or a
//! projected scan. [`run`] answers one row group at a time:
//!
//! 1. The zone maps rule out groups a numeric range filter cannot match.
//! 2. The group's bytes are walked once, and only the columns the query
//!    names are kept (projection pushdown), as spans into the group's
//!    bytes. A numeric column is parsed once into a `Vec<f64>`.
//! 3. The filter runs column by column into a selection mask.
//! 4. Aggregates fold the selected rows in row order, so a sum adds in the
//!    same order as the eager reference and matches it bit for bit.
//!
//! Working memory is one group's kept columns, the mask, and the
//! accumulators (one set per distinct key for a group-by).
//!
//! [`Query::parse_ask`] reads the question lines a `data` card already
//! takes (`sum(qty)`, `mean(price) where city == "Oslo"`,
//! `sum(qty) by city`, `count where qty > 500`, `id, qty where qty > 990`)
//! into a query, so a streaming card answers the same lines.
// r[impl data.stream.pushdown]

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::{parse_num, Records, Source, Span, Table, Zone, GROUP_ROWS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

impl CmpOp {
    pub fn holds(self, o: Ordering) -> bool {
        match self {
            CmpOp::Lt => o == Ordering::Less,
            CmpOp::Le => o != Ordering::Greater,
            CmpOp::Gt => o == Ordering::Greater,
            CmpOp::Ge => o != Ordering::Less,
            CmpOp::Eq => o == Ordering::Equal,
            CmpOp::Ne => o != Ordering::Equal,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// Compared numerically. A cell that is not a number matches only `!=`.
    Num(f64),
    /// Compared as text, byte order.
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pred {
    Cmp { col: usize, op: CmpOp, lit: Lit },
    And(Box<Pred>, Box<Pred>),
    Or(Box<Pred>, Box<Pred>),
    Not(Box<Pred>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Agg {
    /// rows that pass the filter
    Count,
    /// numeric cells of a column
    CountOf(usize),
    Sum(usize),
    Mean(usize),
    Min(usize),
    Max(usize),
}

impl Agg {
    pub fn col(&self) -> Option<usize> {
        match *self {
            Agg::Count => None,
            Agg::CountOf(c) | Agg::Sum(c) | Agg::Mean(c) | Agg::Min(c) | Agg::Max(c) => Some(c),
        }
    }
    fn name(&self, header: &[String]) -> String {
        let (f, c) = match *self {
            Agg::Count => return "count".into(),
            Agg::CountOf(c) => ("count", c),
            Agg::Sum(c) => ("sum", c),
            Agg::Mean(c) => ("mean", c),
            Agg::Min(c) => ("min", c),
            Agg::Max(c) => ("max", c),
        };
        format!("{f}({})", header.get(c).map(String::as_str).unwrap_or("?"))
    }
}

/// What to compute. With `aggs` empty the query is a scan: it returns
/// the matching rows `offset .. offset + limit` (projected to `select`)
/// and how many rows match in all.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub filter: Option<Pred>,
    pub aggs: Vec<Agg>,
    pub group_by: Vec<usize>,
    pub select: Option<Vec<usize>>,
    pub offset: u64,
    pub limit: usize,
}

impl Default for Query {
    fn default() -> Self {
        Query { filter: None, aggs: Vec::new(), group_by: Vec::new(), select: None, offset: 0, limit: 50 }
    }
}

/// Most distinct keys a group-by keeps. Past it the query fails, because
/// the accumulators would grow with the rows instead of the keys.
pub const MAX_GROUPS: usize = 100_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// One value per aggregate (`None`: no numeric cell to fold).
    Scalars { names: Vec<String>, values: Vec<Option<f64>>, matched: u64 },
    /// One row of values per distinct key, in first-seen order.
    Groups { by: Vec<String>, names: Vec<String>, keys: Vec<Vec<String>>, values: Vec<Vec<Option<f64>>>, matched: u64 },
    /// The matching rows asked for, their row numbers, and the total match count.
    Rows { columns: Vec<String>, rows: Vec<Vec<String>>, row_ids: Vec<u64>, matched: u64 },
}

impl Query {
    pub fn agg_names(&self, header: &[String]) -> Vec<String> {
        self.aggs.iter().map(|a| a.name(header)).collect()
    }

    /// Columns the query reads, each once.
    fn columns(&self, ncols: usize) -> Vec<usize> {
        let mut need = vec![false; ncols];
        fn walk(p: &Pred, need: &mut [bool]) {
            match p {
                Pred::Cmp { col, .. } => need[*col] = true,
                Pred::And(a, b) | Pred::Or(a, b) => {
                    walk(a, need);
                    walk(b, need);
                }
                Pred::Not(a) => walk(a, need),
            }
        }
        if let Some(p) = &self.filter {
            walk(p, &mut need);
        }
        for a in &self.aggs {
            if let Some(c) = a.col() {
                need[c] = true;
            }
        }
        for &c in &self.group_by {
            need[c] = true;
        }
        if self.aggs.is_empty() {
            match &self.select {
                Some(s) => s.iter().for_each(|&c| need[c] = true),
                None => need.iter_mut().for_each(|n| *n = true),
            }
        }
        (0..ncols).filter(|&c| need[c]).collect()
    }

    /// Read a `data` card question line. The forms:
    ///
    /// - `count`, `count where …`
    /// - `sum(c)`, `mean(c)`/`avg(c)`, `min(c)`, `max(c)`, `count(c)`, several
    ///   joined by commas, then optional `where …` and `by c[, c]`
    /// - `c[, c] where …` or `rows where …`: a scan of the matching rows
    ///
    /// A filter is comparisons `c op value` (`<`, `<=`, `>`, `>=`, `==`, `=`,
    /// `!=`) joined by `and`/`or` (`and` binds tighter), with `not` and
    /// parentheses. A value is a number, a quoted string, or a bare word.
    pub fn parse_ask(text: &str, header: &[String]) -> Result<Query, String> {
        let toks = lex(text)?;
        let mut p = Parser { toks, i: 0, header };
        let q = p.ask()?;
        if p.i < p.toks.len() {
            return Err(format!("did not expect `{}`", p.toks[p.i].show()));
        }
        Ok(q)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Num(f64),
    Str(String),
    Op(&'static str),
}

impl Tok {
    fn show(&self) -> String {
        match self {
            Tok::Word(w) => w.clone(),
            Tok::Num(n) => n.to_string(),
            Tok::Str(s) => format!("\"{s}\""),
            Tok::Op(o) => o.to_string(),
        }
    }
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let b: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' || c == '\'' || c == '`' {
            let q = c;
            let mut j = i + 1;
            let mut t = String::new();
            while j < b.len() && b[j] != q {
                t.push(b[j]);
                j += 1;
            }
            if j >= b.len() {
                return Err("a quote is not closed".into());
            }
            // a backquoted name is a column word, the others are text
            out.push(if q == '`' { Tok::Word(t) } else { Tok::Str(t) });
            i = j + 1;
        } else if c.is_ascii_digit() || (c == '-' && i + 1 < b.len() && (b[i + 1].is_ascii_digit() || b[i + 1] == '.')) || (c == '.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == '.' || b[j] == 'e' || b[j] == 'E' || b[j] == '_' || b[j] == ',' && j + 1 < b.len() && b[j + 1].is_ascii_digit() && out_is_number_ctx(&b, i)) {
                if (b[j] == 'e' || b[j] == 'E') && j + 1 < b.len() && (b[j + 1] == '-' || b[j + 1] == '+') {
                    j += 1;
                }
                j += 1;
            }
            if j < b.len() && (b[j] == '-' || b[j] == ':') && j + 1 < b.len() && b[j + 1].is_ascii_digit() {
                // a date or a time: text, compared in byte order
                while j < b.len() && (b[j].is_ascii_alphanumeric() || matches!(b[j], '-' | ':' | '.' | '+')) {
                    j += 1;
                }
                out.push(Tok::Str(b[i..j].iter().collect()));
                i = j;
                continue;
            }
            let lit: String = b[i..j].iter().filter(|&&c| c != '_' && c != ',').collect();
            out.push(Tok::Num(lit.parse().map_err(|_| format!("`{}` is not a number", b[i..j].iter().collect::<String>()))?));
            i = j;
        } else if c.is_alphanumeric() || c == '_' {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_alphanumeric() || b[j] == '_' || b[j] == '-' && j + 1 < b.len() && b[j + 1].is_alphanumeric()) {
                j += 1;
            }
            out.push(Tok::Word(b[i..j].iter().collect()));
            i = j;
        } else {
            let two: String = b[i..(i + 2).min(b.len())].iter().collect();
            let op2: Option<&'static str> = match two.as_str() {
                "<=" => Some("<="),
                ">=" => Some(">="),
                "==" => Some("=="),
                "!=" | "<>" => Some("!="),
                _ => None,
            };
            let op: &'static str = match op2 {
                Some(o) => {
                    i += 2;
                    o
                }
                None => {
                    i += 1;
                    match c {
                        '<' => "<",
                        '>' => ">",
                        '=' => "==",
                        '(' => "(",
                        ')' => ")",
                        ',' => ",",
                        '≤' => "<=",
                        '≥' => ">=",
                        '≠' => "!=",
                        _ => return Err(format!("did not expect `{c}`")),
                    }
                }
            };
            out.push(Tok::Op(op));
        }
    }
    Ok(out)
}

/// `1,234` groups digits only in a value position (after a comparison),
/// never in a list of aggregates or columns.
fn out_is_number_ctx(b: &[char], start: usize) -> bool {
    let before: String = b[..start].iter().rev().skip_while(|c| c.is_whitespace()).take(2).collect::<String>().chars().rev().collect();
    before.ends_with('<') || before.ends_with('>') || before.ends_with('=') || before.ends_with('≤') || before.ends_with('≥') || before.ends_with('≠')
}

struct Parser<'a> {
    toks: Vec<Tok>,
    i: usize,
    header: &'a [String],
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i)
    }
    fn word_is(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Word(x)) if x.eq_ignore_ascii_case(w))
    }
    fn op_is(&self, o: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(x)) if *x == o)
    }
    fn eat_op(&mut self, o: &str) -> Result<(), String> {
        if self.op_is(o) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected `{o}`"))
        }
    }

    fn col(&mut self) -> Result<usize, String> {
        match self.peek().cloned() {
            Some(Tok::Word(w)) => {
                self.i += 1;
                resolve(&w, self.header).ok_or_else(|| format!("no column `{w}` (columns: {})", self.header.join(", ")))
            }
            Some(t) => Err(format!("expected a column name, got `{}`", t.show())),
            None => Err("expected a column name".into()),
        }
    }

    fn ask(&mut self) -> Result<Query, String> {
        let mut q = Query::default();
        if self.word_is("rows") || self.word_is("all") {
            self.i += 1;
        } else if self.word_is("count") && !matches!(self.toks.get(self.i + 1), Some(Tok::Op("("))) {
            self.i += 1;
            q.aggs.push(Agg::Count);
        } else {
            // aggregates or a column list
            let mut cols = Vec::new();
            loop {
                if let Some(Tok::Word(w)) = self.peek().cloned() {
                    let f = w.to_ascii_lowercase();
                    if matches!(self.toks.get(self.i + 1), Some(Tok::Op("("))) && ["sum", "mean", "avg", "min", "max", "count"].contains(&f.as_str()) {
                        self.i += 2;
                        let a = if f == "count" && self.op_is(")") {
                            Agg::Count
                        } else {
                            let c = self.col()?;
                            match f.as_str() {
                                "sum" => Agg::Sum(c),
                                "mean" | "avg" => Agg::Mean(c),
                                "min" => Agg::Min(c),
                                "max" => Agg::Max(c),
                                _ => Agg::CountOf(c),
                            }
                        };
                        self.eat_op(")")?;
                        q.aggs.push(a);
                    } else if f == "count" && resolve("count", self.header).is_none() {
                        self.i += 1;
                        q.aggs.push(Agg::Count);
                    } else {
                        cols.push(self.col()?);
                    }
                } else {
                    return Err("expected an aggregate like sum(col), a column, or `count`".into());
                }
                if self.op_is(",") {
                    self.i += 1;
                    continue;
                }
                break;
            }
            if !q.aggs.is_empty() && !cols.is_empty() {
                return Err("mix of aggregates and plain columns: put the columns after `by`".into());
            }
            if !cols.is_empty() {
                q.select = Some(cols);
            }
        }
        if self.word_is("where") {
            self.i += 1;
            q.filter = Some(self.or()?);
        }
        if self.word_is("by") {
            self.i += 1;
            if q.aggs.is_empty() {
                return Err("`by` needs an aggregate before it, like sum(qty) by city".into());
            }
            loop {
                q.group_by.push(self.col()?);
                if self.op_is(",") {
                    self.i += 1;
                    continue;
                }
                break;
            }
        }
        // `where` may also follow `by`
        if q.filter.is_none() && self.word_is("where") {
            self.i += 1;
            q.filter = Some(self.or()?);
        }
        if q.aggs.is_empty() && q.select.is_some() && q.filter.is_none() {
            return Err("a column list needs `where …` (or ask sum(col), count, …)".into());
        }
        Ok(q)
    }

    fn or(&mut self) -> Result<Pred, String> {
        let mut a = self.and()?;
        while self.word_is("or") {
            self.i += 1;
            let b = self.and()?;
            a = Pred::Or(Box::new(a), Box::new(b));
        }
        Ok(a)
    }
    fn and(&mut self) -> Result<Pred, String> {
        let mut a = self.unary()?;
        while self.word_is("and") {
            self.i += 1;
            let b = self.unary()?;
            a = Pred::And(Box::new(a), Box::new(b));
        }
        Ok(a)
    }
    fn unary(&mut self) -> Result<Pred, String> {
        if self.word_is("not") {
            self.i += 1;
            return Ok(Pred::Not(Box::new(self.unary()?)));
        }
        if self.op_is("(") {
            self.i += 1;
            let p = self.or()?;
            self.eat_op(")")?;
            return Ok(p);
        }
        let col = self.col()?;
        let op = match self.peek() {
            Some(Tok::Op("<")) => CmpOp::Lt,
            Some(Tok::Op("<=")) => CmpOp::Le,
            Some(Tok::Op(">")) => CmpOp::Gt,
            Some(Tok::Op(">=")) => CmpOp::Ge,
            Some(Tok::Op("==")) => CmpOp::Eq,
            Some(Tok::Op("!=")) => CmpOp::Ne,
            _ => return Err(format!("expected a comparison after `{}`", self.header[col])),
        };
        self.i += 1;
        let lit = match self.peek().cloned() {
            Some(Tok::Num(n)) => Lit::Num(n),
            Some(Tok::Str(s)) => Lit::Text(s),
            Some(Tok::Word(w)) => Lit::Text(w),
            _ => return Err("expected a value to compare with".into()),
        };
        self.i += 1;
        Ok(Pred::Cmp { col, op, lit })
    }
}

/// A column by name: exact, then without case, then a header's first word
/// (`qty` finds `qty kg` and `qty (kg)`).
pub fn resolve(name: &str, header: &[String]) -> Option<usize> {
    header
        .iter()
        .position(|h| h == name)
        .or_else(|| header.iter().position(|h| h.eq_ignore_ascii_case(name)))
        .or_else(|| {
            header.iter().position(|h| {
                h.split(|c: char| c.is_whitespace() || c == '(' || c == '[').next().map(|w| w.eq_ignore_ascii_case(name)).unwrap_or(false)
            })
        })
}

// ---- execution ------------------------------------------------------

/// One decoded column of one row group.
struct Col {
    spans: Vec<Span>,
    nums: Option<Vec<f64>>,
}

#[derive(Clone, Copy)]
struct Acc {
    n: f64,
    sum: f64,
    min: f64,
    max: f64,
    cnt: f64,
}

const ACC0: Acc = Acc { n: 0.0, sum: 0.0, min: f64::INFINITY, max: f64::NEG_INFINITY, cnt: 0.0 };

fn finish(aggs: &[Agg], accs: &[Acc]) -> Vec<Option<f64>> {
    aggs.iter()
        .zip(accs)
        .map(|(a, acc)| match a {
            Agg::Count => Some(acc.cnt),
            Agg::CountOf(_) => Some(acc.n),
            Agg::Sum(_) => Some(acc.sum),
            Agg::Mean(_) => (acc.n > 0.0).then(|| acc.sum / acc.n),
            Agg::Min(_) => (acc.n > 0.0).then_some(acc.min),
            Agg::Max(_) => (acc.n > 0.0).then_some(acc.max),
        })
        .collect()
}

/// Can any row of a group with this zone pass `op lit`?
fn zone_may(z: &Zone, op: CmpOp, x: f64) -> bool {
    match op {
        CmpOp::Lt => z.min < x,
        CmpOp::Le => z.min <= x,
        CmpOp::Gt => z.max > x,
        CmpOp::Ge => z.max >= x,
        CmpOp::Eq => z.min <= x && x <= z.max,
        // text cells match `!=` a number too
        CmpOp::Ne => z.has_text || !(z.min == x && z.max == x),
    }
}

/// False only when the zone maps prove no row of group `g` passes `p`.
fn group_may<S: Source>(t: &Table<S>, g: usize, p: &Pred) -> bool {
    match p {
        Pred::And(a, b) => group_may(t, g, a) && group_may(t, g, b),
        Pred::Or(a, b) => group_may(t, g, a) || group_may(t, g, b),
        Pred::Not(_) => true,
        Pred::Cmp { col, op, lit: Lit::Num(x) } => match t.zones[*col][g] {
            Some(z) if z.min <= z.max => zone_may(&z, *op, *x),
            // a group with no numeric cell in this column passes only `!=`
            Some(z) => *op == CmpOp::Ne && z.has_text,
            None => true,
        },
        Pred::Cmp { .. } => true,
    }
}

fn eval(p: &Pred, cols: &[Option<Col>], buf: &[u8], n: usize, mask: &mut [bool]) {
    match p {
        Pred::And(a, b) => {
            eval(a, cols, buf, n, mask);
            let mut m2 = vec![true; n];
            eval(b, cols, buf, n, &mut m2);
            mask.iter_mut().zip(m2).for_each(|(x, y)| *x &= y);
        }
        Pred::Or(a, b) => {
            let mut m1 = vec![true; n];
            let mut m2 = vec![true; n];
            eval(a, cols, buf, n, &mut m1);
            eval(b, cols, buf, n, &mut m2);
            mask.iter_mut().zip(m1.iter().zip(m2)).for_each(|(x, (a, b))| *x &= *a || b);
        }
        Pred::Not(a) => {
            let mut m1 = vec![true; n];
            eval(a, cols, buf, n, &mut m1);
            mask.iter_mut().zip(m1).for_each(|(x, y)| *x &= !y);
        }
        Pred::Cmp { col, op, lit } => {
            let c = cols[*col].as_ref().expect("filter column decoded");
            match lit {
                Lit::Num(x) => {
                    let nums = c.nums.as_ref().expect("numeric column parsed");
                    for (m, v) in mask.iter_mut().zip(nums) {
                        if *m {
                            *m = if v.is_nan() { *op == CmpOp::Ne } else { op.holds(v.partial_cmp(x).unwrap()) };
                        }
                    }
                }
                Lit::Text(t) => {
                    let tb = t.as_bytes();
                    for (m, sp) in mask.iter_mut().zip(&c.spans) {
                        if *m {
                            let o = if sp.escaped { sp.text(buf).as_bytes().cmp(tb) } else { sp.bytes(buf).cmp(tb) };
                            *m = op.holds(o);
                        }
                    }
                }
            }
        }
    }
}

fn needs_num(q: &Query, c: usize) -> bool {
    fn walk(p: &Pred, c: usize) -> bool {
        match p {
            Pred::Cmp { col, lit: Lit::Num(_), .. } => *col == c,
            Pred::Cmp { .. } => false,
            Pred::And(a, b) | Pred::Or(a, b) => walk(a, c) || walk(b, c),
            Pred::Not(a) => walk(a, c),
        }
    }
    q.aggs.iter().any(|a| a.col() == Some(c)) || q.filter.as_ref().map(|p| walk(p, c)).unwrap_or(false)
}

pub(crate) fn run<S: Source>(t: &mut Table<S>, q: &Query) -> Result<Answer, String> {
    let ncols = t.header().len();
    let check = |c: usize| if c < ncols { Ok(()) } else { Err(format!("column {c} is out of range")) };
    for c in q.columns(ncols) {
        check(c)?;
    }
    let need = q.columns(ncols);
    let numeric: Vec<bool> = (0..ncols).map(|c| need.contains(&c) && needs_num(q, c)).collect();
    let header = t.header().to_vec();
    let groups = t.groups();

    let mut scalar = vec![ACC0; q.aggs.len()];
    let mut gkeys: Vec<Vec<String>> = Vec::new();
    let mut gat: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut gaccs: Vec<Vec<Acc>> = Vec::new();
    let sel_cols: Vec<usize> = q.select.clone().unwrap_or_else(|| (0..ncols).collect());
    let mut out_rows: Vec<Vec<String>> = Vec::new();
    let mut row_ids: Vec<u64> = Vec::new();
    let mut matched = 0u64;
    let mut spans: Vec<Span> = Vec::new();
    let mut key: Vec<u8> = Vec::new();

    for g in 0..groups {
        if let Some(p) = &q.filter {
            if !group_may(t, g, p) {
                continue;
            }
        }
        let n = t.group_len(g);
        let bytes = t.group_bytes(g);
        // decode only the needed columns, as spans
        let mut cols: Vec<Option<Col>> = (0..ncols).map(|c| need.contains(&c).then(|| Col { spans: Vec::with_capacity(n), nums: None })).collect();
        let mut rec = Records::new(&bytes, t.sep());
        let mut got = 0usize;
        while got < n && rec.next_into(&mut spans) {
            for &c in &need {
                let sp = spans.get(c).copied().unwrap_or(Span { start: 0, end: 0, escaped: false });
                cols[c].as_mut().unwrap().spans.push(sp);
            }
            got += 1;
        }
        let n = got;
        // parse numeric columns once, and note their zone
        let mut zones: Vec<(usize, Zone)> = Vec::new();
        for c in 0..ncols {
            if !numeric[c] {
                continue;
            }
            let col = cols[c].as_mut().unwrap();
            let mut z = Zone { min: f64::INFINITY, max: f64::NEG_INFINITY, has_text: false };
            let nums: Vec<f64> = col
                .spans
                .iter()
                .map(|sp| {
                    let b = sp.bytes(&bytes);
                    match parse_num(b) {
                        Some(v) => {
                            z.min = z.min.min(v);
                            z.max = z.max.max(v);
                            v
                        }
                        None => {
                            if b.iter().any(|c| !c.is_ascii_whitespace()) {
                                z.has_text = true;
                            }
                            f64::NAN
                        }
                    }
                })
                .collect();
            col.nums = Some(nums);
            zones.push((c, z));
        }
        let mut mask = vec![true; n];
        if let Some(p) = &q.filter {
            eval(p, &cols, &bytes, n, &mut mask);
        }
        let base = (g * GROUP_ROWS) as u64;
        for (r, &keep) in mask.iter().enumerate() {
            if !keep {
                continue;
            }
            if q.aggs.is_empty() {
                if matched >= q.offset && out_rows.len() < q.limit {
                    out_rows.push(sel_cols.iter().map(|&c| cols[c].as_ref().unwrap().spans[r].text(&bytes).into_owned()).collect());
                    row_ids.push(base + r as u64);
                }
                matched += 1;
                continue;
            }
            matched += 1;
            let accs: &mut [Acc] = if q.group_by.is_empty() {
                &mut scalar
            } else {
                key.clear();
                for &c in &q.group_by {
                    let sp = cols[c].as_ref().unwrap().spans[r];
                    key.extend_from_slice(sp.text(&bytes).as_bytes());
                    key.push(0x1f);
                }
                let k = match gat.get(&key) {
                    Some(&k) => k,
                    None => {
                        if gkeys.len() >= MAX_GROUPS {
                            return Err(format!("more than {MAX_GROUPS} distinct keys: group by fewer columns"));
                        }
                        gkeys.push(q.group_by.iter().map(|&c| cols[c].as_ref().unwrap().spans[r].text(&bytes).into_owned()).collect());
                        gaccs.push(vec![ACC0; q.aggs.len()]);
                        gat.insert(key.clone(), gkeys.len() - 1);
                        gkeys.len() - 1
                    }
                };
                &mut gaccs[k]
            };
            for (a, acc) in q.aggs.iter().zip(accs.iter_mut()) {
                acc.cnt += 1.0;
                if let Some(c) = a.col() {
                    let v = cols[c].as_ref().unwrap().nums.as_ref().unwrap()[r];
                    if !v.is_nan() {
                        acc.n += 1.0;
                        acc.sum += v;
                        acc.min = acc.min.min(v);
                        acc.max = acc.max.max(v);
                    }
                }
            }
        }
        drop(bytes);
        if n == t.group_len(g) {
            for (c, z) in zones {
                t.zones[c][g] = Some(z);
            }
        }
    }

    Ok(if !q.aggs.is_empty() && q.group_by.is_empty() {
        Answer::Scalars { names: q.agg_names(&header), values: finish(&q.aggs, &scalar), matched }
    } else if !q.aggs.is_empty() {
        Answer::Groups {
            by: q.group_by.iter().map(|&c| header[c].clone()).collect(),
            names: q.agg_names(&header),
            keys: gkeys,
            values: gaccs.iter().map(|a| finish(&q.aggs, a)).collect(),
            matched,
        }
    } else {
        Answer::Rows { columns: sel_cols.iter().map(|&c| header[c].clone()).collect(), rows: out_rows, row_ids, matched }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eager;

    fn h(cols: &[&str]) -> Vec<String> {
        cols.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_the_card_forms() {
        let hd = h(&["id", "city", "qty kg", "price"]);
        let q = Query::parse_ask("sum(qty)", &hd).unwrap();
        assert_eq!(q.aggs, vec![Agg::Sum(2)]);
        let q = Query::parse_ask("mean(price) where city == \"Oslo\" and qty >= 1,000", &hd).unwrap();
        assert_eq!(q.aggs, vec![Agg::Mean(3)]);
        assert_eq!(
            q.filter,
            Some(Pred::And(
                Box::new(Pred::Cmp { col: 1, op: CmpOp::Eq, lit: Lit::Text("Oslo".into()) }),
                Box::new(Pred::Cmp { col: 2, op: CmpOp::Ge, lit: Lit::Num(1000.0) })
            ))
        );
        let q = Query::parse_ask("sum(qty), count by city", &hd).unwrap();
        assert_eq!(q.aggs, vec![Agg::Sum(2), Agg::Count]);
        assert_eq!(q.group_by, vec![1]);
        let q = Query::parse_ask("count where not (price < 5 or city = Lima)", &hd).unwrap();
        assert_eq!(q.aggs, vec![Agg::Count]);
        let q = Query::parse_ask("id, price where qty > 990", &hd).unwrap();
        assert_eq!(q.select, Some(vec![0, 3]));
        assert!(Query::parse_ask("sum(nope)", &hd).unwrap_err().contains("no column"));
        assert!(Query::parse_ask("id, price", &hd).is_err());
    }

    fn fixture() -> String {
        let cities = ["Oslo", "Lima", "Pune", "Kyiv", "Baku"];
        let mut s = String::from("id,city,qty,price,note\n");
        for i in 0..20_000u64 {
            let note = match i % 9 {
                0 => "\"has, comma\"".to_string(),
                1 => "\"line\nbreak \"\"q\"\"\"".to_string(),
                2 => String::new(),
                _ => format!("n{i}"),
            };
            let qty = if i % 97 == 0 { "n/a".to_string() } else { ((i * 37) % 1000).to_string() };
            let price = format!("{}.{:02}", (i * 7919) % 1000, i % 100);
            s.push_str(&format!("{i},{},{qty},{price},{note}\n", cities[(i % 5) as usize]));
            if i % 1234 == 0 {
                s.push('\n');
            }
        }
        s
    }

    #[test]
    fn streaming_matches_eager_on_every_form() {
        let s = fixture();
        let mut t = Table::open(s.as_bytes().to_vec()).unwrap();
        let e = eager::parse(s.as_bytes());
        assert_eq!(t.rows() as usize, e.rows.len());
        assert_eq!(t.header(), e.header.as_slice());
        let asks = [
            "count",
            "sum(qty)",
            "sum(qty), mean(price), min(price), max(price), count(qty)",
            "count where qty > 500",
            "sum(price) where city == Oslo and qty <= 100",
            "mean(qty) where city != \"Lima\" or price > 900",
            "count where qty != 3",
            "count where not (qty < 10)",
            "sum(qty), count by city",
            "mean(price) by city, qty where qty < 4",
            "id, note where qty > 995",
            "rows where note == \"has, comma\"",
            "count where note > \"n5\"",
            "max(qty) where qty > 2000",
        ];
        for a in asks {
            let q = Query::parse_ask(a, t.header()).unwrap();
            // twice: the second run uses the zone maps the first one filled
            let got1 = t.query(&q).unwrap();
            let got2 = t.query(&q).unwrap();
            let want = e.query(&q);
            assert_eq!(got1, want, "{a}");
            assert_eq!(got2, want, "{a} (zone maps)");
        }
    }

    #[test]
    fn scan_pages_with_offset() {
        let s = fixture();
        let mut t = Table::open(s.as_bytes().to_vec()).unwrap();
        let e = eager::parse(s.as_bytes());
        let mut q = Query::parse_ask("id, qty where qty >= 900", t.header()).unwrap();
        q.offset = 1500;
        q.limit = 30;
        assert_eq!(t.query(&q).unwrap(), e.query(&q));
    }

    #[test]
    fn zone_maps_skip_groups() {
        // ids rise, so after one pass a high range filter needs the two
        // groups that hold ids 49000..49999
        let mut s = String::from("id,v\n");
        for i in 0..50_000 {
            s.push_str(&format!("{i},{}\n", i % 10));
        }
        let mut t = Table::open(s.into_bytes()).unwrap();
        let q = Query::parse_ask("count where id >= 49000", t.header()).unwrap();
        assert_eq!(t.query(&q).unwrap(), Answer::Scalars { names: vec!["count".into()], values: vec![Some(1000.0)], matched: 1000 });
        let skipped = (0..t.groups()).filter(|&g| !group_may(&t, g, q.filter.as_ref().unwrap())).count();
        assert_eq!(skipped, t.groups() - 2);
    }
}
