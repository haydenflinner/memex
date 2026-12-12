//! Arrow IPC files: the only exchange format between stages. Writes are
//! deterministic for one build — fixed batch size, fixed zstd level, no
//! timestamps — and always go through `FILE.tmp` + rename.

use std::io::BufWriter;


use arrow::array::{Array, ArrayRef, RecordBatch};
use arrow::datatypes::{DataType, SchemaRef};
use arrow::ipc::reader::FileReader;
use arrow::ipc::writer::{FileWriter, IpcWriteOptions};
use arrow::ipc::CompressionType;
use arrow::util::display::array_value_to_string;

use crate::{Fail, R};

/// Result tasks write 4,096-row batches so a window is one seek.
pub const RESULT_BATCH_ROWS: usize = 4096;
pub const DEFAULT_BATCH_ROWS: usize = 65_536;

pub fn write_options() -> R<IpcWriteOptions> {
    IpcWriteOptions::default()
        .try_with_compression(Some(CompressionType::ZSTD))
        .map_err(|e| Fail::query(format!("ipc options: {e}")))
}

/// Collect a record-batch stream's rows, emitting batches of exactly
/// `batch_rows` (the tail keeps the rest).
pub struct Rebatcher {
    schema: SchemaRef,
    batch_rows: usize,
    hold: Vec<RecordBatch>,
    held: usize,
}

impl Rebatcher {
    pub fn new(schema: SchemaRef, batch_rows: usize) -> Rebatcher {
        Rebatcher { schema, batch_rows: batch_rows.max(1), hold: Vec::new(), held: 0 }
    }

    /// Drain ready batches after pushing `b`.
    pub fn push(&mut self, b: RecordBatch, out: &mut Vec<RecordBatch>) -> R<()> {
        self.hold.push(b);
        self.held += self.hold.last().map(|b| b.num_rows()).unwrap_or(0);
        while self.held >= self.batch_rows {
            let take = std::mem::take(&mut self.hold);
            let joined = arrow::compute::concat_batches(&self.schema, take.iter())?;
            out.push(joined.slice(0, self.batch_rows));
            let tail = joined.slice(self.batch_rows, joined.num_rows() - self.batch_rows);
            self.held = tail.num_rows();
            self.hold = if tail.num_rows() > 0 { vec![tail] } else { Vec::new() };
        }
        Ok(())
    }

    pub fn finish(mut self, out: &mut Vec<RecordBatch>) -> R<()> {
        if !self.hold.is_empty() {
            let take = std::mem::take(&mut self.hold);
            let joined = arrow::compute::concat_batches(&self.schema, take.iter())?;
            let mut at = 0;
            while at < joined.num_rows() {
                out.push(joined.slice(at, (joined.num_rows() - at).min(self.batch_rows)));
                at += self.batch_rows;
            }
        }
        Ok(())
    }
}

/// Write batches to `path` as one zstd IPC file (via `path.tmp`).
pub fn write_ipc(path: &std::path::Path, schema: &SchemaRef, batches: &[RecordBatch]) -> R<u64> {
    let tmp = tmp_path(path);
    let f = std::fs::File::create(&tmp)?;
    let mut w = FileWriter::try_new_with_options(BufWriter::new(f), schema, write_options()?).map_err(|e| Fail::query(format!("ipc writer: {e}")))?;
    for b in batches {
        w.write(b).map_err(|e| Fail::query(format!("ipc write: {e}")))?;
    }
    w.finish().map_err(|e| Fail::query(format!("ipc finish: {e}")))?;
    std::fs::rename(&tmp, path)?;
    Ok(std::fs::metadata(path)?.len())
}

fn tmp_path(path: &std::path::Path) -> std::path::PathBuf {
    let mut p = path.as_os_str().to_os_string();
    p.push(".tmp");
    p.into()
}

/// A streaming IPC writer: batches land in `path.tmp` as they arrive and
/// `finish` renames to `path`.
pub struct IpcSink {
    w: FileWriter<BufWriter<std::fs::File>>,
    tmp: std::path::PathBuf,
    path: std::path::PathBuf,
}

impl IpcSink {
    pub fn new(path: &std::path::Path, schema: &SchemaRef) -> R<IpcSink> {
        let tmp = tmp_path(path);
        let f = std::fs::File::create(&tmp)?;
        let w = FileWriter::try_new_with_options(BufWriter::new(f), schema, write_options()?).map_err(|e| Fail::query(format!("ipc writer: {e}")))?;
        Ok(IpcSink { w, tmp, path: path.to_path_buf() })
    }
    pub fn write(&mut self, b: &RecordBatch) -> R<()> {
        self.w.write(b).map_err(|e| Fail::query(format!("ipc write: {e}")))
    }
    pub fn finish(mut self) -> R<u64> {
        self.w.finish().map_err(|e| Fail::query(format!("ipc finish: {e}")))?;
        std::fs::rename(&self.tmp, &self.path)?;
        Ok(std::fs::metadata(&self.path)?.len())
    }
}

// ---- reading ------------------------------------------------------------

/// One open IPC file: schema, block count, the row count of batch 0.
pub struct IpcFile {
    pub reader: FileReader<std::fs::File>,
    pub batches: usize,
    pub first_rows: usize,
}

pub fn open_ipc(path: &std::path::Path) -> R<IpcFile> {
    let f = std::fs::File::open(path)?;
    let mut reader = FileReader::try_new(f, None).map_err(|e| Fail::query(format!("ipc open {}: {e}", path.display())))?;
    let batches = reader.num_batches();
    let first_rows = if batches == 0 {
        0
    } else {
        batch_at(&mut reader, 0)?.num_rows()
    };
    Ok(IpcFile { reader, batches, first_rows })
}

/// Random-access read of batch `i`.
pub fn batch_at(reader: &mut FileReader<std::fs::File>, i: usize) -> R<RecordBatch> {
    reader.set_index(i).map_err(|e| Fail::query(format!("ipc seek: {e}")))?;
    reader
        .next()
        .ok_or_else(|| Fail::query("ipc batch missing"))?
        .map_err(|e| Fail::query(format!("ipc batch: {e}")))
}

impl IpcFile {
    /// Total rows. The worker writes fixed-size batches (only the last one
    /// is short), so two block reads give the exact count.
    pub fn total_rows(&mut self) -> R<u64> {
        if self.batches == 0 {
            return Ok(0);
        }
        if self.batches == 1 {
            return Ok(self.first_rows as u64);
        }
        let last = batch_at(&mut self.reader, self.batches - 1)?.num_rows();
        Ok((self.batches as u64 - 1) * self.first_rows as u64 + last as u64)
    }
}

// ---- cell formatting ------------------------------------------------------

/// A cell as text, formatted the way the streaming table prints cells:
/// numbers in plain decimal, dates and timestamps as ISO, null as "".
pub fn cell_text(col: &ArrayRef, row: usize) -> R<String> {
    if col.is_null(row) {
        return Ok(String::new());
    }
    array_value_to_string(col.as_ref(), row).map_err(|e| Fail::query(format!("cell format: {e}")))
}

/// A cell as the value the streaming table's parser would see: the same
/// text `cell_text` prints, plus its `parse_num` value when it is one.
pub fn cell_pair(col: &ArrayRef, row: usize) -> R<(String, Option<f64>)> {
    let t = cell_text(col, row)?;
    let n = literate_streamtab::parse_num(t.as_bytes());
    Ok((t, n))
}

/// A cell as a JSON value for `sql` output: numbers stay numbers, the rest
/// is text (dates as ISO strings, null as null).
pub fn cell_json(col: &ArrayRef, row: usize) -> R<serde_json::Value> {
    if col.is_null(row) {
        return Ok(serde_json::Value::Null);
    }
    let v = match col.data_type() {
        DataType::Boolean => {
            let b = arrow::array::cast::as_boolean_array(col).value(row);
            serde_json::Value::Bool(b)
        }
        t if t.is_primitive() && !matches!(t, DataType::Float16 | DataType::Float32 | DataType::Float64) => {
            let s = array_value_to_string(col.as_ref(), row)?;
            s.parse::<i64>().map(serde_json::Value::from).or_else(|_| s.parse::<u64>().map(serde_json::Value::from)).unwrap_or_else(|_| serde_json::Value::String(s))
        }
        DataType::Float16 | DataType::Float32 | DataType::Float64 => {
            let s = array_value_to_string(col.as_ref(), row)?;
            s.parse::<f64>().map(serde_json::Value::from).unwrap_or(serde_json::Value::String(s))
        }
        _ => serde_json::Value::String(array_value_to_string(col.as_ref(), row)?),
    };
    Ok(v)
}

/// `num` or `text`, the kind a streaming card reports for the column.
pub fn kind_of(dt: &DataType) -> &'static str {
    match dt {
        DataType::Int8 | DataType::Int16 | DataType::Int32 | DataType::Int64 | DataType::UInt8 | DataType::UInt16 | DataType::UInt32 | DataType::UInt64
        | DataType::Float16 | DataType::Float32 | DataType::Float64 | DataType::Decimal128(_, _) | DataType::Decimal256(_, _) => "num",
        _ => "text",
    }
}
