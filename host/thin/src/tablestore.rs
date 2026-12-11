//! 📒/table-store on the thin: the page-level work behind `table_append`
//! and `table_query`, kept off the network so a test can drive it.
//!
//! The text grammar lives in `literate_page::table`, the segment codec in
//! `literate_eval::pl`. This module joins them to a page: segments go to
//! the page's blob map, and the card text is rewritten in one splice.
// r[impl data.store.ops]

use literate_page::table::Table;
use literate_page::Page;
use serde_json::{json, Value};

/// Rows a store table's tail holds before it is sealed into a segment.
pub const SEAL: usize = 500;

/// A store table on `page`, read from card `id`.
pub fn load(page: &Page, id: &str) -> Result<Table, String> {
    let c = page.cards().into_iter().find(|c| c.id == id).ok_or("no such card")?;
    if c.kind != "data" {
        return Err(format!("card {id:.8} is a `{}` card, not `data`", c.kind));
    }
    Table::parse(&c.text).ok_or_else(|| {
        format!("card {id:.8} is not a store table: its first line must be a one-word name, then the header")
    })
}

/// Append `rows` to the table on card `id`. Each full `SEAL` rows of tail
/// become one Parquet segment blob. Returns the receipt fields.
pub fn append(page: &mut Page, id: &str, rows: &[String]) -> Result<Value, String> {
    let mut t = load(page, id)?;
    // a row with the wrong field count would only fail at the next seal,
    // and then every append after it: refuse the batch here, naming the row
    let sep = literal_sep(&t.header);
    let want = split(&t.header, sep).len();
    for (i, r) in rows.iter().enumerate().filter(|(_, r)| !r.trim().is_empty()) {
        let got = split(r.trim_end_matches(['\r', '\n']), sep).len();
        if got != want {
            return Err(format!("row {i} has {got} fields, the header has {want}: {r:?}"));
        }
    }
    let before = t.rows();
    t.append(rows);
    let mut sealed = 0;
    while t.due(SEAL) {
        // seal exactly SEAL rows at a time, so every segment is one size
        let rest = t.tail.split_off(SEAL);
        t.seal(|h, r| {
            let bytes = literate_eval::pl::rows_to_parquet(h, r)?;
            page.put_blob(&bytes).map_err(|e| e.to_string())
        })?;
        t.tail = rest;
        sealed += 1;
    }
    let text = t.render();
    let len = page.cards().into_iter().find(|c| c.id == id).map(|c| c.text.encode_utf16().count()).unwrap_or(0);
    page.splice_card(id, 0, len, &text).map_err(|e| e.to_string())?;
    Ok(json!({"added": t.rows() - before, "rows": t.rows(), "tail": t.tail.len(),
              "segs": t.segs.len(), "sealed": sealed, "name": t.name}))
}

use literate_eval::pl::{table_split as split, table_unquote as unquote};

/// The thin holds the document lock across the append and its receipt.
pub fn append_once(page: &mut Page, id: &str, rows: &[String], key: &str) -> Result<Value, String> {
    let receipt = format!("table_append#{id}#{key}");
    let payload = blake3::hash(json!(rows).to_string().as_bytes()).to_hex().to_string();
    if let Some(had) = page.op_receipt(&receipt) {
        if had != payload {
            return Err("idempotency_key already used with different rows".into());
        }
        let t = load(page, id)?;
        return Ok(json!({"added": 0, "rows": t.rows(), "tail": t.tail.len(),
                         "segs": t.segs.len(), "sealed": 0, "name": t.name, "replayed": true}));
    }
    let mut info = append(page, id, rows)?;
    page.set_op_receipt(&receipt, &payload).map_err(|e| e.to_string())?;
    info["replayed"] = json!(false);
    Ok(info)
}

fn literal_sep(header: &str) -> char {
    literate_eval::pl::table_sep(header)
}

/// Every row of the table on card `id`, segments then tail.
pub fn read(page: &Page, id: &str) -> Result<(Table, Vec<String>), String> {
    let t = load(page, id)?;
    let sep = literate_eval::pl::table_sep(&t.header);
    let rows = t.all_rows(|tok| {
        let bytes = page.blob(tok).ok_or_else(|| format!("segment {tok} is missing from the page's blobs"))?;
        literate_eval::pl::parquet_to_rows(&bytes, sep)
    })?;
    Ok((t, rows))
}

/// What a query asks: `where` equalities, `select` columns, the `last` N.
#[derive(Default)]
pub struct Ask {
    pub filter: Vec<(String, String)>,
    pub select: Option<Vec<String>>,
    pub last: usize,
}

/// Answer `ask` over the table on card `id`. The receipt gives `total` and
/// `matched`, so a reader knows what it did not get.
pub fn query(page: &Page, id: &str, ask: &Ask) -> Result<Value, String> {
    let (t, rows) = read(page, id)?;
    let sep = literate_eval::pl::table_sep(&t.header);
    let names: Vec<String> = split(&t.header, sep).into_iter().map(unquote).collect();
    let col = |n: &str| {
        names.iter().position(|h| h == n).ok_or_else(|| format!("no column `{n}`; the header is {:?}", t.header))
    };
    let want: Vec<(usize, &str)> =
        ask.filter.iter().map(|(k, v)| Ok((col(k)?, v.as_str()))).collect::<Result<_, String>>()?;
    let pick: Option<Vec<usize>> = match &ask.select {
        Some(xs) => Some(xs.iter().map(|x| col(x)).collect::<Result<_, _>>()?),
        None => None,
    };
    let matched: Vec<&String> = rows
        .iter()
        .filter(|r| {
            want.is_empty() || {
                let f = split(r, sep);
                want.iter().all(|(i, v)| f.get(*i).is_some_and(|x| unquote(x) == *v))
            }
        })
        .collect();
    let from = matched.len().saturating_sub(ask.last);
    let sep_s = sep.to_string();
    let cut = |r: &str| match &pick {
        None => r.to_string(),
        Some(p) => {
            let f = split(r, sep);
            p.iter().map(|i| f.get(*i).copied().unwrap_or("")).collect::<Vec<_>>().join(&sep_s)
        }
    };
    let out: Vec<String> = matched[from..].iter().map(|r| cut(r)).collect();
    Ok(json!({"name": t.name, "header": cut(&t.header), "rows": out,
              "total": rows.len(), "matched": matched.len(), "segs": t.segs.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_with(text: &str) -> (Page, String) {
        let mut p = Page::new().unwrap();
        let id = p.add_card(48.0, 48.0, 520.0, "data", text).unwrap();
        (p, id)
    }

    // r[verify data.store.ops]
    #[test]
    fn a_hundred_thousand_rows_stay_a_short_card() {
        let (mut p, id) = page_with("ledger\nid\tat\tby\twhat");
        let start = std::time::Instant::now();
        let mut want = Vec::new();
        for batch in 0..200 {
            let rows: Vec<String> =
                (0..500).map(|i| format!("{:06}\t1795{:09}\t@b{}\tpost", batch * 500 + i, batch * 500 + i, i % 9)).collect();
            want.extend(rows.iter().cloned());
            append(&mut p, &id, &rows).unwrap();
        }
        let wrote = start.elapsed();
        let (t, rows) = read(&p, &id).unwrap();
        assert_eq!(rows, want, "every row reads back as written");
        assert_eq!(t.segs.len(), 200);
        assert!(t.tail.is_empty());
        // the card holds segment lines, not rows
        let text = p.cards().into_iter().find(|c| c.id == id).unwrap().text;
        assert_eq!(text.lines().count(), 202, "name + 200 seg lines + header");
        // a filtered query over all of it
        let q = Ask { filter: vec![("by".into(), "@b3".into())], select: Some(vec!["id".into()]), last: 3 };
        let start = std::time::Instant::now();
        let r = query(&p, &id, &q).unwrap();
        let took = start.elapsed();
        assert_eq!(r["total"], 100_000);
        assert_eq!(r["matched"], 100_000 / 500 * (500 / 9 + if 500 % 9 > 3 { 1 } else { 0 }));
        assert_eq!(r["header"], "id");
        assert_eq!(r["rows"].as_array().unwrap().len(), 3);
        eprintln!("100k rows: wrote in {wrote:?}, queried in {took:?}, {} blobs", p.blob_count());
    }

    #[test]
    fn keyed_append_replays_after_sealing_and_rejects_a_changed_payload() {
        let (mut p, id) = page_with("log\nkey,event");
        let rows: Vec<String> = (0..SEAL).map(|i| format!("{i},event")).collect();
        let first = append_once(&mut p, &id, &rows, "batch").unwrap();
        assert_eq!(first["sealed"], 1);
        append(&mut p, &id, &["extra,event".into()]).unwrap();
        assert_eq!(append_once(&mut p, &id, &rows, "batch").unwrap(),
                   json!({"added": 0, "rows": SEAL + 1, "tail": 1, "segs": 1,
                          "sealed": 0, "name": "log", "replayed": true}));
        assert!(append_once(&mut p, &id, &["0,changed".into()], "batch").is_err());
        assert_eq!(read(&p, &id).unwrap().1, [rows, vec!["extra,event".into()]].concat());
    }

    #[test]
    fn append_seals_only_whole_segments() {
        let (mut p, id) = page_with("log\nn,v");
        let rows: Vec<String> = (0..1234).map(|i| format!("{i:04},x{}", i % 3)).collect();
        let r = append(&mut p, &id, &rows).unwrap();
        assert_eq!((r["rows"].as_u64(), r["segs"].as_u64(), r["tail"].as_u64(), r["sealed"].as_u64()),
                   (Some(1234), Some(2), Some(234), Some(2)));
        assert_eq!(read(&p, &id).unwrap().1, rows);
        let q = query(&p, &id, &Ask { filter: vec![("v".into(), "x0".into())], select: None, last: 2 }).unwrap();
        assert_eq!(q["matched"], 412);
        assert_eq!(q["rows"], json!(["1230,x0", "1233,x0"]), "1233 = 3 × 411");
    }

    #[test]
    fn a_row_with_the_wrong_field_count_is_refused_whole() {
        let (mut p, id) = page_with("log\nn\tv\tw");
        let e = append(&mut p, &id, &["1\ta\tx".to_string(), "2\tb".to_string()]).unwrap_err();
        assert!(e.contains("row 1 has 2 fields, the header has 3"), "{e}");
        // nothing landed, not even the good row
        assert_eq!(read(&p, &id).unwrap().1.len(), 0);
    }

    // the clerk's card is CSV with quoted fields that hold commas
    #[test]
    fn quoted_csv_rows_append_seal_and_query_by_value() {
        let (mut p, id) = page_with("clerk\nid,at,from,card,act,head");
        let rows: Vec<String> = (0..600)
            .map(|i| format!(r###"{i},17951{i:08},"@b{}","c{i}","post","## take x — @b{}, {i}cr (auto:true)""###, i % 4, i % 4))
            .collect();
        let r = append(&mut p, &id, &rows).unwrap();
        assert_eq!((r["segs"].as_u64(), r["tail"].as_u64()), (Some(1), Some(100)));
        assert_eq!(read(&p, &id).unwrap().1, rows, "quoted rows read back byte for byte");
        let q = query(&p, &id, &Ask { filter: vec![("from".into(), "@b2".into())], select: Some(vec!["id".into()]), last: 2 }).unwrap();
        assert_eq!(q["matched"], 150);
        assert_eq!(q["rows"], json!(["594", "598"]));
        // a comma inside quotes is not a field break; one outside is
        assert!(append(&mut p, &id, &[r#"1,2,"a,b",c,d"#.to_string()]).unwrap_err().contains("5 fields"));
    }

    #[test]
    fn a_card_that_is_not_a_store_table_is_refused() {
        let (mut p, id) = page_with("food qty\nrice 12");
        assert!(append(&mut p, &id, &["oats 3".to_string()]).unwrap_err().contains("one-word name"));
        let code = p.add_card(48.0, 400.0, 520.0, "code", "let x = 1").unwrap();
        assert!(load(&p, &code).unwrap_err().contains("not `data`"));
        let (p2, id2) = page_with("log\nn,v\n1,a");
        let e = query(&p2, &id2, &Ask { filter: vec![("w".into(), "a".into())], select: None, last: 5 }).unwrap_err();
        assert!(e.contains("no column `w`"));
    }
}
