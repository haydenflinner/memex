//! The eager reference: parse every row into memory, then answer queries
//! over the rows. Tests check the streaming path against it; nothing on a
//! live path uses it. It is written separately from the streaming parser
//! (a byte state machine over the whole input) so the two can disagree.

use crate::query::{Agg, Answer, CmpOp, Lit, Pred, Query};

pub struct Eager {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Parse a whole CSV/TSV file. Same dialect as [`crate::Table`].
pub fn parse(bytes: &[u8]) -> Eager {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut field: Vec<u8> = Vec::new();
    let mut rec: Vec<String> = Vec::new();
    let mut in_q = false;
    let mut was_quoted = false;
    let mut line_start = true;
    let mut i = 0;
    let n = bytes.len();
    // the separator comes from the first non-blank line
    let first_line = {
        let mut k = 0;
        loop {
            let e = bytes[k..].iter().position(|&b| b == b'\n').map(|p| k + p).unwrap_or(n);
            let l = &bytes[k..e];
            if !(l.is_empty() || l == b"\r") || e >= n {
                break l;
            }
            k = e + 1;
        }
    };
    let sp = crate::detect_sep(first_line);
    let finish_field = |field: &mut Vec<u8>, rec: &mut Vec<String>, quoted: bool, at_end: bool| {
        let mut f = std::mem::take(field);
        if !quoted && at_end && f.last() == Some(&b'\r') {
            f.pop();
        }
        rec.push(String::from_utf8_lossy(&f).into_owned());
    };
    while i < n {
        let b = bytes[i];
        if in_q {
            if b == b'"' {
                if i + 1 < n && bytes[i + 1] == b'"' {
                    field.push(b'"');
                    i += 2;
                    continue;
                }
                in_q = false;
            } else {
                field.push(b);
            }
            i += 1;
            continue;
        }
        if line_start && (b == b'\n' || (b == b'\r' && (i + 1 == n || bytes[i + 1] == b'\n'))) {
            i += if b == b'\r' && i + 1 < n { 2 } else { 1 };
            continue;
        }
        line_start = false;
        if b == b'"' && field.is_empty() && !was_quoted {
            in_q = true;
            was_quoted = true;
        } else if b == sp {
            finish_field(&mut field, &mut rec, was_quoted, false);
            was_quoted = false;
        } else if b == b'\n' {
            finish_field(&mut field, &mut rec, was_quoted, true);
            was_quoted = false;
            records.push(std::mem::take(&mut rec));
            line_start = true;
        } else if !was_quoted {
            field.push(b);
        }
        i += 1;
    }
    if !line_start {
        finish_field(&mut field, &mut rec, was_quoted, true);
        records.push(rec);
    }
    let mut it = records.into_iter();
    let header: Vec<String> = it.next().unwrap_or_default().into_iter().map(|h| h.trim().to_string()).collect();
    let w = header.len();
    let rows = it
        .map(|mut r| {
            r.resize(w, String::new());
            r
        })
        .collect();
    Eager { header, rows }
}

fn num(s: &str) -> Option<f64> {
    crate::parse_num(s.as_bytes())
}

fn test(p: &Pred, row: &[String]) -> bool {
    match p {
        Pred::And(a, b) => test(a, row) && test(b, row),
        Pred::Or(a, b) => test(a, row) || test(b, row),
        Pred::Not(a) => !test(a, row),
        Pred::Cmp { col, op, lit } => {
            let cell = row[*col].as_str();
            match lit {
                Lit::Num(x) => match num(cell) {
                    Some(v) => op.holds(v.partial_cmp(x).unwrap()),
                    None => *op == CmpOp::Ne,
                },
                Lit::Text(t) => op.holds(cell.cmp(t.as_str())),
            }
        }
    }
}

#[derive(Clone)]
struct Acc {
    n: f64,
    sum: f64,
    min: f64,
    max: f64,
    cnt: f64,
}

fn new_acc() -> Acc {
    Acc { n: 0.0, sum: 0.0, min: f64::INFINITY, max: f64::NEG_INFINITY, cnt: 0.0 }
}

fn fold(aggs: &[Agg], accs: &mut [Acc], row: &[String]) {
    for (a, acc) in aggs.iter().zip(accs.iter_mut()) {
        acc.cnt += 1.0;
        if let Some(c) = a.col() {
            if let Some(v) = num(&row[c]) {
                acc.n += 1.0;
                acc.sum += v;
                acc.min = acc.min.min(v);
                acc.max = acc.max.max(v);
            }
        }
    }
}

fn values(aggs: &[Agg], accs: &[Acc]) -> Vec<Option<f64>> {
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

impl Eager {
    /// The eager answer to `q`, in the same shape as the streaming one.
    pub fn query(&self, q: &Query) -> Answer {
        let keep = |r: &Vec<String>| q.filter.as_ref().map(|p| test(p, r)).unwrap_or(true);
        if !q.aggs.is_empty() && q.group_by.is_empty() {
            let mut accs = vec![new_acc(); q.aggs.len()];
            let mut matched = 0u64;
            for r in self.rows.iter().filter(|r| keep(r)) {
                matched += 1;
                fold(&q.aggs, &mut accs, r);
            }
            return Answer::Scalars { names: q.agg_names(&self.header), values: values(&q.aggs, &accs), matched };
        }
        if !q.aggs.is_empty() {
            let mut order: Vec<Vec<String>> = Vec::new();
            let mut at: std::collections::HashMap<Vec<String>, usize> = Default::default();
            let mut accs: Vec<Vec<Acc>> = Vec::new();
            let mut matched = 0u64;
            for r in self.rows.iter().filter(|r| keep(r)) {
                matched += 1;
                let key: Vec<String> = q.group_by.iter().map(|&c| r[c].clone()).collect();
                let k = *at.entry(key.clone()).or_insert_with(|| {
                    order.push(key);
                    accs.push(vec![new_acc(); q.aggs.len()]);
                    order.len() - 1
                });
                fold(&q.aggs, &mut accs[k], r);
            }
            let vals = accs.iter().map(|a| values(&q.aggs, a)).collect();
            return Answer::Groups {
                by: q.group_by.iter().map(|&c| self.header[c].clone()).collect(),
                names: q.agg_names(&self.header),
                keys: order,
                values: vals,
                matched,
            };
        }
        let cols: Vec<usize> = q.select.clone().unwrap_or_else(|| (0..self.header.len()).collect());
        let mut matched = 0u64;
        let mut rows = Vec::new();
        let mut first = Vec::new();
        for (i, r) in self.rows.iter().enumerate() {
            if !keep(r) {
                continue;
            }
            if matched >= q.offset && rows.len() < q.limit {
                rows.push(cols.iter().map(|&c| r[c].clone()).collect());
                first.push(i as u64);
            }
            matched += 1;
        }
        Answer::Rows { columns: cols.iter().map(|&c| self.header[c].clone()).collect(), rows, row_ids: first, matched }
    }
}
