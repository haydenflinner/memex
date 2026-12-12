//! `memex-df ask --file F --q TEXT` — answer a `data` card question line
//! over an IPC result file. The line is parsed by literate-streamtab's own
//! grammar so it cannot drift from the browser table; the fold matches its
//! semantics (first-seen group order, f64 accumulators, absolute row ids,
//! `matched` = rows passing the filter).

use std::cmp::Ordering;
use std::collections::HashMap;

use literate_streamtab::query::{Agg, CmpOp, Lit, Pred, Query};
use literate_streamtab::Answer;

use crate::{arrowio, cli::Args, R};

pub fn cmd_ask(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let file = args.req("file")?;
    let text = args.req("q")?;
    let path = std::path::PathBuf::from(&file);
    let mut ipc = arrowio::open_ipc(&path)?;
    let schema = ipc.reader.schema();
    let header: Vec<String> = schema.fields().iter().map(|f| f.name().clone()).collect();
    match run_ask(&mut ipc, &text, &header) {
        Ok(a) => println!("{}", answer_json(&a)),
        Err(e) => println!("{}", serde_json::json!({"kind": "error", "msg": e})),
    }
    Ok(())
}

/// The same JSON `StreamTable.ask` returns in the browser.
pub fn answer_json(a: &Answer) -> serde_json::Value {
    match a {
        Answer::Scalars { names, values, matched } => serde_json::json!({ "kind": "scalars", "names": names, "values": values, "matched": matched }),
        Answer::Groups { by, names, keys, values, matched } => {
            serde_json::json!({ "kind": "groups", "by": by, "names": names, "keys": keys, "values": values, "matched": matched })
        }
        Answer::Rows { columns, rows, row_ids, matched } => {
            serde_json::json!({ "kind": "rows", "columns": columns, "rows": rows, "rowIds": row_ids, "matched": matched })
        }
    }
}

fn run_ask(ipc: &mut arrowio::IpcFile, text: &str, header: &[String]) -> Result<Answer, String> {
    let q = Query::parse_ask(text, header)?;
    let ncols = header.len();
    let need = columns_needed(&q, ncols);
    for &c in &need {
        if c >= ncols {
            return Err(format!("column {c} is out of range"));
        }
    }
    // which columns are folded numerically (an aggregate column, or a
    // filter compared to a number)
    let numeric: Vec<bool> = (0..ncols).map(|c| need.contains(&c) && needs_num(&q, c)).collect();

    let mut scalar = vec![ACC0; q.aggs.len()];
    let mut gkeys: Vec<Vec<String>> = Vec::new();
    let mut gat: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut gaccs: Vec<Vec<Acc>> = Vec::new();
    let sel_cols: Vec<usize> = q.select.clone().unwrap_or_else(|| (0..ncols).collect());
    let mut out_rows: Vec<Vec<String>> = Vec::new();
    let mut row_ids: Vec<u64> = Vec::new();
    let mut matched = 0u64;
    let mut key: Vec<u8> = Vec::new();
    let mut row_no = 0u64;

    for bi in 0..ipc.batches {
        let batch = crate::arrowio::batch_at(&mut ipc.reader, bi).map_err(|e| e.to_string())?;
        let n = batch.num_rows();
        // decode the needed columns of this batch once each
        let mut texts: HashMap<usize, Vec<String>> = HashMap::new();
        let mut nums: HashMap<usize, Vec<f64>> = HashMap::new();
        for &c in &need {
            let col = batch.column(c);
            let mut t = Vec::with_capacity(n);
            let mut nums_v = Vec::with_capacity(n);
            for r in 0..n {
                let (text, num) = arrowio::cell_pair(col, r).map_err(|e| e.msg)?;
                nums_v.push(num.unwrap_or(f64::NAN));
                t.push(text);
            }
            texts.insert(c, t);
            if numeric[c] || q.group_by.contains(&c) || aggs_need_col(&q.aggs, c) {
                nums.insert(c, nums_v);
            }
        }
        let cols = Cols { texts: &texts, nums: &nums };
        let mut mask = vec![true; n];
        if let Some(p) = &q.filter {
            eval(p, &cols, n, &mut mask);
        }
        for (r, &keep) in mask.iter().enumerate() {
            if !keep {
                continue;
            }
            if q.aggs.is_empty() {
                if matched >= q.offset && out_rows.len() < q.limit {
                    out_rows.push(sel_cols.iter().map(|&c| cols.text(c, r).to_string()).collect());
                    row_ids.push(row_no + r as u64);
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
                    key.extend_from_slice(cols.text(c, r).as_bytes());
                    key.push(0x1f);
                }
                match gat.get(&key) {
                    Some(&k) => &mut gaccs[k],
                    None => {
                        if gkeys.len() >= literate_streamtab::query::MAX_GROUPS {
                            return Err(format!("more than {} distinct keys: group by fewer columns", literate_streamtab::query::MAX_GROUPS));
                        }
                        gkeys.push(q.group_by.iter().map(|&c| cols.text(c, r).to_string()).collect());
                        gaccs.push(vec![ACC0; q.aggs.len()]);
                        let k = gkeys.len() - 1;
                        gat.insert(key.clone(), k);
                        &mut gaccs[k]
                    }
                }
            };
            for (a, acc) in q.aggs.iter().zip(accs.iter_mut()) {
                acc.cnt += 1.0;
                if let Some(c) = a.col() {
                    let v = cols.num(c, r);
                    if !v.is_nan() {
                        acc.n += 1.0;
                        acc.sum += v;
                        acc.min = acc.min.min(v);
                        acc.max = acc.max.max(v);
                    }
                }
            }
        }
        row_no += n as u64;
    }

    Ok(if !q.aggs.is_empty() && q.group_by.is_empty() {
        Answer::Scalars { names: q.agg_names(header), values: finish(&q.aggs, &scalar), matched }
    } else if !q.aggs.is_empty() {
        Answer::Groups {
            by: q.group_by.iter().map(|&c| header[c].clone()).collect(),
            names: q.agg_names(header),
            keys: gkeys,
            values: gaccs.iter().map(|a| finish(&q.aggs, a)).collect(),
            matched,
        }
    } else {
        Answer::Rows { columns: sel_cols.iter().map(|&c| header[c].clone()).collect(), rows: out_rows, row_ids, matched }
    })
}

/// The columns a query reads, each once (mirrors `Query::columns`).
fn columns_needed(q: &Query, ncols: usize) -> Vec<usize> {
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
    if let Some(p) = &q.filter {
        walk(p, &mut need);
    }
    for a in &q.aggs {
        if let Some(c) = a.col() {
            need[c] = true;
        }
    }
    for &c in &q.group_by {
        need[c] = true;
    }
    if q.aggs.is_empty() {
        match &q.select {
            Some(s) => s.iter().for_each(|&c| need[c] = true),
            None => need.iter_mut().for_each(|n| *n = true),
        }
    }
    (0..ncols).filter(|&c| need[c]).collect()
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
    aggs_need_col(&q.aggs, c) || q.filter.as_ref().map(|p| walk(p, c)).unwrap_or(false)
}

fn aggs_need_col(aggs: &[Agg], c: usize) -> bool {
    aggs.iter().any(|a| a.col() == Some(c))
}

struct Cols<'a> {
    texts: &'a HashMap<usize, Vec<String>>,
    nums: &'a HashMap<usize, Vec<f64>>,
}

impl Cols<'_> {
    fn text(&self, c: usize, r: usize) -> &str {
        &self.texts[&c][r]
    }
    fn num(&self, c: usize, r: usize) -> f64 {
        self.nums.get(&c).map(|v| v[r]).unwrap_or(f64::NAN)
    }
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

fn eval(p: &Pred, cols: &Cols, n: usize, mask: &mut [bool]) {
    match p {
        Pred::And(a, b) => {
            eval(a, cols, n, mask);
            let mut m2 = vec![true; n];
            eval(b, cols, n, &mut m2);
            mask.iter_mut().zip(m2).for_each(|(x, y)| *x &= y);
        }
        Pred::Or(a, b) => {
            let mut m1 = vec![true; n];
            let mut m2 = vec![true; n];
            eval(a, cols, n, &mut m1);
            eval(b, cols, n, &mut m2);
            mask.iter_mut().zip(m1.iter().zip(m2.iter())).for_each(|(x, (a, b))| *x &= *a || *b);
        }
        Pred::Not(a) => {
            let mut m1 = vec![true; n];
            eval(a, cols, n, &mut m1);
            mask.iter_mut().zip(m1).for_each(|(x, y)| *x = !y);
        }
        Pred::Cmp { col, op, lit } => match lit {
            Lit::Num(x) => {
                for (m, r) in mask.iter_mut().zip(0..n) {
                    if *m {
                        let v = cols.num(*col, r);
                        *m = if v.is_nan() { *op == CmpOp::Ne } else { op.holds(v.partial_cmp(x).unwrap_or(Ordering::Greater)) };
                    }
                }
            }
            Lit::Text(t) => {
                let tb = t.as_bytes();
                for (m, r) in mask.iter_mut().zip(0..n) {
                    if *m {
                        *m = op.holds(cols.text(*col, r).as_bytes().cmp(tb));
                    }
                }
            }
        },
    }
}
