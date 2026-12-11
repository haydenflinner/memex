//! Streaming `data` card tables (literate-streamtab) for the browser. The
//! CSV bytes live in wasm linear memory, not on the JS heap, and only the
//! row groups a window or a query touches are ever decoded. Built into
//! pkg-lite too: a streaming card opens without the eval module.
// r[impl data.stream.wasm]

use literate_streamtab::query::resolve;
use literate_streamtab::{synth, Answer, IndexBuilder, Kind, Query, Table};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct StreamTable {
    t: Table<Vec<u8>>,
}

fn answer_json(a: &Answer) -> serde_json::Value {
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

#[wasm_bindgen]
impl StreamTable {
    /// Index CSV/TSV bytes (copied once into wasm memory).
    #[wasm_bindgen(js_name = fromBytes)]
    pub fn from_bytes(bytes: Vec<u8>) -> StreamTable {
        StreamTable { t: Table::open(bytes).expect("memory source does not fail") }
    }

    /// The deterministic demo table (`id,city,qty,price,day`), generated
    /// in wasm memory and indexed.
    pub fn synth(rows: f64) -> StreamTable {
        StreamTable::from_bytes(synth::csv(rows.max(0.0) as u64))
    }

    #[wasm_bindgen(getter)]
    pub fn rows(&self) -> f64 {
        self.t.rows() as f64
    }

    #[wasm_bindgen(getter)]
    pub fn groups(&self) -> f64 {
        self.t.groups() as f64
    }

    #[wasm_bindgen(getter, js_name = byteLen)]
    pub fn byte_len(&self) -> f64 {
        self.t.byte_len() as f64
    }

    /// Bytes kept besides the source: the row-group index and zone maps.
    #[wasm_bindgen(getter, js_name = residentBytes)]
    pub fn resident_bytes(&self) -> f64 {
        self.t.resident_bytes() as f64
    }

    pub fn header(&self) -> Vec<String> {
        self.t.header().to_vec()
    }

    /// `num` or `text` per column, guessed from the first row group.
    pub fn kinds(&self) -> Vec<String> {
        self.t.kinds().iter().map(|k| if *k == Kind::Num { "num" } else { "text" }.to_string()).collect()
    }

    /// Rows `offset .. offset + limit` as an array of string arrays.
    pub fn window(&self, offset: f64, limit: u32) -> js_sys::Array {
        let out = js_sys::Array::new();
        self.t.window_each(offset.max(0.0) as u64, limit as usize, |cells| {
            let row = js_sys::Array::new_with_length(cells.len() as u32);
            for (i, c) in cells.iter().enumerate() {
                row.set(i as u32, JsValue::from_str(c));
            }
            out.push(&row);
        });
        out
    }

    /// Answer a `data` card question line (`sum(qty) where city == Oslo`,
    /// `count by city`, `id, qty where qty > 990`) over every row, one row
    /// group at a time. Returns the answer as JSON; a line the table cannot
    /// answer comes back as `{"kind":"error","msg":…}`, never a throw.
    pub fn ask(&mut self, text: &str) -> String {
        match self.t.ask(text) {
            Ok(a) => answer_json(&a).to_string(),
            Err(e) => serde_json::json!({ "kind": "error", "msg": e }).to_string(),
        }
    }

    /// A scan page: the rows matching `filter` (a `where` clause body, or
    /// empty for every row) from match `offset`, `limit` of them, projected
    /// to `columns` (comma-separated names, or empty for all).
    pub fn scan(&mut self, columns: &str, filter: &str, offset: f64, limit: u32) -> String {
        let header = self.t.header().to_vec();
        let run = |t: &mut Table<Vec<u8>>| -> Result<Answer, String> {
            let mut q = if filter.trim().is_empty() { Query::default() } else { Query::parse_ask(&format!("rows where {filter}"), &header)? };
            if !columns.trim().is_empty() {
                let cols = columns
                    .split(',')
                    .map(|c| resolve(c.trim(), &header).ok_or_else(|| format!("no column `{}`", c.trim())))
                    .collect::<Result<Vec<_>, _>>()?;
                q.select = Some(cols);
            }
            q.offset = offset.max(0.0) as u64;
            q.limit = limit as usize;
            t.query(&q)
        };
        match run(&mut self.t) {
            Ok(a) => answer_json(&a).to_string(),
            Err(e) => serde_json::json!({ "kind": "error", "msg": e }).to_string(),
        }
    }
}

/// Bytes that arrive in pieces (a fetch body): each piece is indexed as it
/// lands, so the table is ready with the last byte.
#[wasm_bindgen]
pub struct StreamTableLoader {
    buf: Vec<u8>,
    b: IndexBuilder,
}

impl Default for StreamTableLoader {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl StreamTableLoader {
    #[wasm_bindgen(constructor)]
    pub fn new() -> StreamTableLoader {
        StreamTableLoader { buf: Vec::new(), b: IndexBuilder::new() }
    }

    /// A loader holding the demo table's bytes (`id,city,qty,price,day`),
    /// not yet indexed: `finish` then times the index pass alone.
    #[wasm_bindgen(js_name = synthBytes)]
    pub fn synth_bytes(rows: f64) -> StreamTableLoader {
        StreamTableLoader { buf: synth::csv(rows.max(0.0) as u64), b: IndexBuilder::new() }
    }

    pub fn push(&mut self, chunk: &[u8]) {
        self.b.feed(chunk);
        self.buf.extend_from_slice(chunk);
    }

    #[wasm_bindgen(getter)]
    pub fn fed(&self) -> f64 {
        self.b.fed() as f64
    }

    #[wasm_bindgen(getter)]
    pub fn rows(&self) -> f64 {
        self.b.rows() as f64
    }

    pub fn finish(self) -> StreamTable {
        if self.b.fed() == 0 && !self.buf.is_empty() {
            // bytes that came in whole (synthBytes): index them now
            return StreamTable::from_bytes(self.buf);
        }
        let idx = self.b.finish();
        StreamTable { t: Table::from_index(self.buf, idx) }
    }
}
