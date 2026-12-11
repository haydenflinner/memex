//! `std::polars` shim. The same thin wrapper over real
//! polars that `mimas/crates/library/src/std_lib/dataframe.rs` provides for the
//! VM, minus the GC handles. `query { … }` blocks arrive here already lowered
//! by the parser into `__q_*` calls, so this file is the whole native surface.

use crate::mrt::{Arr, MErr};
use polars::prelude::{col as pl_col, lit as pl_lit, when as pl_when, *};

#[derive(Clone)]
pub struct DataFrame(pub polars::frame::DataFrame);

/// A `polars::prelude::Expr` node. Composable, not yet evaluated.
#[derive(Clone, Debug)]
pub struct PlExpr(pub polars::prelude::Expr);

#[derive(Clone)]
pub struct GroupBy(pub LazyGroupBy);

/// The dynamically-typed operand the VM carries as `Val` in query space.
/// Columns are `PlExpr`; scalars auto-promote via `pl_lit()` like `q_expr` does.
#[derive(Clone, Debug)]
pub enum QVal {
    Expr(PlExpr),
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Arr(Vec<QVal>),
    Null,
}

impl QVal {
    fn expr(self) -> Result<polars::prelude::Expr, MErr> {
        Ok(match self {
            QVal::Expr(e) => e.0,
            QVal::Int(i) => pl_lit(i),
            QVal::Float(f) => pl_lit(f),
            QVal::Bool(b) => pl_lit(b),
            QVal::Str(s) => pl_lit(s),
            other => return Err(format!("expected a column expression, got {other:?}")),
        })
    }
    fn text(&self) -> Result<&str, MErr> {
        match self {
            QVal::Str(s) => Ok(s),
            _ => Err("expected a text argument".into()),
        }
    }
}

impl From<PlExpr> for QVal {
    fn from(e: PlExpr) -> Self {
        QVal::Expr(e)
    }
}
impl From<i64> for QVal {
    fn from(v: i64) -> Self {
        QVal::Int(v)
    }
}
impl From<i32> for QVal {
    fn from(v: i32) -> Self {
        QVal::Int(v as i64)
    }
}
impl From<f64> for QVal {
    fn from(v: f64) -> Self {
        QVal::Float(v)
    }
}
impl From<bool> for QVal {
    fn from(v: bool) -> Self {
        QVal::Bool(v)
    }
}
impl From<String> for QVal {
    fn from(v: String) -> Self {
        QVal::Str(v)
    }
}
impl From<&str> for QVal {
    fn from(v: &str) -> Self {
        QVal::Str(v.to_string())
    }
}
/// `null` in arg position emits `None`, this single `Option` impl lets
/// inference settle on `Option<PlExpr>` for `x.into()` sites.
impl From<Option<PlExpr>> for QVal {
    fn from(_: Option<PlExpr>) -> Self {
        QVal::Null
    }
}
impl<T: Into<QVal> + Clone> From<Arr<T>> for QVal {
    fn from(v: Arr<T>) -> Self {
        QVal::Arr(v.iter().cloned().map(Into::into).collect())
    }
}

/// Binary ops where either side is a `PlExpr`. Mirrors `val::bin`'s
/// dataframe fast-path: build an `Expr` tree, scalars promote via `pl_lit()`.
#[derive(Clone, Copy)]
pub enum PlOp {
    Add,
    Sub,
    Mul,
    Div,
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
    Ne,
    And,
    Or,
}

pub fn pl_bin(a: impl Into<QVal>, op: PlOp, b: impl Into<QVal>) -> PlExpr {
    let a = a.into().expr().expect("pl_bin lhs");
    let b = b.into().expr().expect("pl_bin rhs");
    PlExpr(match op {
        PlOp::Add => a + b,
        PlOp::Sub => a - b,
        PlOp::Mul => a * b,
        PlOp::Div => a / b,
        PlOp::Gt => a.gt(b),
        PlOp::Ge => a.gt_eq(b),
        PlOp::Lt => a.lt(b),
        PlOp::Le => a.lt_eq(b),
        PlOp::Eq => a.eq(b),
        PlOp::Ne => a.neq(b),
        PlOp::And => a.and(b),
        PlOp::Or => a.or(b),
    })
}

// -- `collect` through the in-memory engine (streaming isn't compiled in) --
fn q_run(lazy: LazyFrame) -> DataFrame {
    DataFrame(
        lazy._with_eager(true)
            .collect()
            .expect("query evaluation failed"),
    )
}

// -- frame constructors -----------------------------------------------------

/// `std::polars::from_csv`. In-memory CSV string → frame.
pub fn from_csv(csv: impl AsRef<str>) -> Result<DataFrame, MErr> {
    use polars_io::prelude::{CsvReadOptions, SerReader};
    CsvReadOptions::default()
        .with_has_header(true)
        .into_reader_with_file_handle(std::io::Cursor::new(csv.as_ref().as_bytes()))
        .finish()
        .map(DataFrame)
        .map_err(|e| format!("from_csv: {e}"))
}

/// `std::polars`'s parquet encode — frame → parquet bytes for the wasm host's
/// export path (the std_lib `to_parquet` twin writes to a host path, which a
/// browser has no use for).
pub fn to_parquet_bytes(df: &DataFrame) -> Result<Vec<u8>, MErr> {
    use polars_io::parquet::write::ParquetWriter;
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut frame = df.0.clone();
    ParquetWriter::new(&mut buf)
        .finish(&mut frame)
        .map_err(|e| format!("to_parquet_bytes: {e}"))?;
    Ok(buf.into_inner())
}

/// The separator a store table splits on: tab when the header has one,
/// otherwise comma. Store tables carry no quoting, so a field never holds
/// its own separator (📒/table-store).
pub fn table_sep(header: &str) -> char {
    if header.contains('\t') { '\t' } else { ',' }
}

/// The fields of one store-table row, split on `sep` outside double
/// quotes (CSV quoting, so `"a, b"` is one field). Each field keeps its
/// text as written, quotes included, so joining the fields with `sep`
/// gives the row back byte for byte. A doubled `""` inside a quoted
/// field toggles twice and stays inside it.
pub fn table_split(row: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut quoted) = (0, false);
    for (i, c) in row.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            out.push(&row[start..i]);
            start = i + c.len_utf8();
        }
    }
    out.push(&row[start..]);
    out
}

/// A field's value, as a `where` compares it: outer quotes dropped and
/// doubled quotes undone (`"say ""hi"""` → `say "hi"`).
pub fn table_unquote(f: &str) -> String {
    let t = f.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].replace("\"\"", "\"")
    } else {
        t.to_string()
    }
}

/// A store table's rows → one Parquet segment. Every column is a string
/// column, so each row reads back exactly as written (no `007` → `7`).
/// A row with a different field count from the header is an error.
// r[impl data.store.codec]
pub fn rows_to_parquet(header: &str, rows: &[String]) -> Result<Vec<u8>, MErr> {
    let sep = table_sep(header);
    let names: Vec<String> = table_split(header, sep).into_iter().map(table_unquote).collect();
    let mut cells: Vec<Vec<&str>> = vec![Vec::with_capacity(rows.len()); names.len()];
    for (i, r) in rows.iter().enumerate() {
        let f = table_split(r, sep);
        if f.len() != names.len() {
            return Err(format!("row {i} has {} fields, the header has {}", f.len(), names.len()));
        }
        for (c, v) in f.into_iter().enumerate() {
            cells[c].push(v);
        }
    }
    // column names must be unique for polars: suffix repeats, the header
    // line itself stays on the card
    let mut seen = std::collections::HashMap::new();
    let cols: Vec<Column> = names
        .iter()
        .zip(cells)
        .enumerate()
        .map(|(i, (n, vals))| {
            let k = seen.entry(n.to_string()).or_insert(0usize);
            *k += 1;
            let name = if n.is_empty() { format!("col{i}") } else if *k > 1 { format!("{n}_{k}") } else { n.to_string() };
            Column::new(name.as_str().into(), vals)
        })
        .collect();
    let frame = polars::frame::DataFrame::new_infer_height(cols).map_err(|e| format!("rows_to_parquet: {e}"))?;
    to_parquet_bytes(&DataFrame(frame))
}

/// One Parquet segment → its rows, each joined back with `sep`.
// r[impl data.store.codec]
pub fn parquet_to_rows(bytes: &[u8], sep: char) -> Result<Vec<String>, MErr> {
    use polars_io::prelude::{ParquetReader, SerReader};
    let frame = ParquetReader::new(std::io::Cursor::new(bytes))
        .finish()
        .map_err(|e| format!("parquet_to_rows: {e}"))?;
    let cols: Vec<Vec<String>> = frame
        .columns()
        .iter()
        .map(|c| {
            let s = c.as_materialized_series();
            let s = s.str().map_err(|e| format!("parquet_to_rows: {e}"))?;
            Ok((0..s.len()).map(|i| s.get(i).unwrap_or("").to_string()).collect())
        })
        .collect::<Result<_, MErr>>()?;
    let sep = sep.to_string();
    Ok((0..frame.height()).map(|r| cols.iter().map(|c| c[r].as_str()).collect::<Vec<_>>().join(&sep)).collect())
}

/// `std::polars::from_json`. A JSON document → frame: a top-level array of
/// objects, or `key`'s array in an envelope object (auto-picked when the
/// document holds exactly one array). Scalar fields become typed columns;
/// scalar arrays flatten into `field_0`/`field_1`/…; deeper arrays become
/// list columns; objects and mixed values keep their JSON text.
pub fn from_json(text: impl AsRef<str>, key: Option<String>) -> Result<DataFrame, MErr> {
    let doc: serde_json::Value =
        serde_json::from_str(text.as_ref()).map_err(|e| format!("from_json: {e}"))?;
    json_columns(json_rows(&doc, key.as_deref())?)
}

fn json_rows<'a>(
    doc: &'a serde_json::Value,
    key: Option<&str>,
) -> Result<&'a Vec<serde_json::Value>, MErr> {
    use serde_json::Value;
    let rows = match (doc, key) {
        (Value::Array(rows), None) => rows,
        (Value::Object(map), Some(k)) => match map.get(k) {
            Some(Value::Array(rows)) => rows,
            Some(_) => return Err(format!("from_json: `{k}` isn't an array")),
            None => return Err(format!("from_json: no field `{k}` in the document")),
        },
        (Value::Object(map), None) => {
            let arrays: Vec<&String> = map
                .iter()
                .filter(|(_, v)| matches!(v, Value::Array(_)))
                .map(|(k, _)| k)
                .collect();
            match arrays.as_slice() {
                [k] => match map.get(k.as_str()) {
                    Some(Value::Array(rows)) => rows,
                    _ => unreachable!(),
                },
                [] => return Err("from_json: the document has no array of rows".into()),
                keys => {
                    return Err(format!(
                        "from_json: the document has several arrays ({}); pass one by name",
                        keys.iter()
                            .map(|k| format!("`{k}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
        }
        (Value::Array(_), Some(_)) => {
            return Err("from_json: the document is already an array; drop the key".into());
        }
        _ => return Err("from_json: expected an array of objects or an object holding one".into()),
    };
    if let Some(bad) = rows.iter().position(|r| !r.is_object()) {
        return Err(format!("from_json: row {bad} isn't an object"));
    }
    Ok(rows)
}

#[derive(Clone, Copy, PartialEq)]
enum JKind {
    Int,
    Float,
    Bool,
    Str,
    ArrScalar,
    ArrDeep,
    Obj,
}

fn jkind(v: &serde_json::Value) -> Option<JKind> {
    use serde_json::Value;
    Some(match v {
        Value::Null => return None,
        Value::Bool(_) => JKind::Bool,
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                JKind::Int
            } else {
                JKind::Float
            }
        }
        Value::String(_) => JKind::Str,
        Value::Array(items) => {
            if items
                .iter()
                .all(|i| !matches!(i, Value::Array(_) | Value::Object(_)))
            {
                JKind::ArrScalar
            } else {
                JKind::ArrDeep
            }
        }
        Value::Object(_) => JKind::Obj,
    })
}

fn merge_kinds(kinds: impl Iterator<Item = JKind>) -> Option<JKind> {
    kinds.fold(None, |acc, k| match (acc, k) {
        (None, k) => Some(k),
        (Some(JKind::Int), JKind::Float) | (Some(JKind::Float), JKind::Int) => Some(JKind::Float),
        (Some(JKind::ArrScalar), JKind::ArrDeep)
        | (Some(JKind::ArrDeep), JKind::ArrScalar)
        | (Some(JKind::ArrDeep), JKind::ArrDeep) => Some(JKind::ArrDeep),
        (Some(a), b) if a == b => acc.or(Some(a)),
        (Some(_), _) => Some(JKind::Str),
    })
}

fn json_columns(rows: &[serde_json::Value]) -> Result<DataFrame, MErr> {
    use serde_json::Value;
    let mut names: Vec<&str> = vec![];
    for row in rows {
        for k in row.as_object().expect("checked").keys() {
            if !names.contains(&k.as_str()) {
                names.push(k.as_str());
            }
        }
    }
    let mut cols: Vec<Column> = vec![];
    for name in names {
        let cells: Vec<Option<&Value>> = rows
            .iter()
            .map(|r| r.as_object().unwrap().get(name))
            .collect();
        json_field(&mut cols, name, &cells)?;
    }
    polars::frame::DataFrame::new_infer_height(cols)
        .map(DataFrame)
        .map_err(|e| format!("from_json: {e}"))
}

fn json_field<'a>(
    cols: &mut Vec<Column>,
    name: &'a str,
    cells: &[Option<&'a serde_json::Value>],
) -> Result<(), MErr> {
    use serde_json::Value;
    let merged = merge_kinds(cells.iter().flatten().filter_map(|v| jkind(v)));
    let name_pl: PlSmallStr = name.into();
    let col = match merged {
        None => Column::new(name_pl, vec![Option::<&str>::None; cells.len()]),
        Some(JKind::Int) => Column::new(
            name_pl,
            cells
                .iter()
                .map(|c| c.and_then(|v| v.as_i64()))
                .collect::<Vec<Option<i64>>>(),
        ),
        Some(JKind::Float) => Column::new(
            name_pl,
            cells
                .iter()
                .map(|c| c.and_then(|v| v.as_f64()))
                .collect::<Vec<Option<f64>>>(),
        ),
        Some(JKind::Bool) => Column::new(
            name_pl,
            cells
                .iter()
                .map(|c| c.and_then(|v| v.as_bool()))
                .collect::<Vec<Option<bool>>>(),
        ),
        Some(JKind::Str) | Some(JKind::Obj) => Column::new(
            name_pl,
            cells
                .iter()
                .map(|c| {
                    c.map(|v| match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                })
                .collect::<Vec<Option<String>>>(),
        ),
        Some(JKind::ArrScalar) => {
            let width = cells
                .iter()
                .flatten()
                .filter_map(|v| v.as_array())
                .map(|a| a.len())
                .max()
                .unwrap_or(0);
            if width == 0 {
                cols.push(Column::new(
                    name_pl,
                    vec![Option::<&str>::None; cells.len()],
                ));
                return Ok(());
            }
            for i in 0..width {
                let inner: Vec<Option<&Value>> = cells
                    .iter()
                    .map(|c| {
                        c.and_then(|v| v.as_array())
                            .and_then(|a| a.get(i))
                            .filter(|v| !v.is_null())
                    })
                    .collect();
                json_field(cols, &format!("{name}_{i}"), &inner)?;
            }
            return Ok(());
        }
        Some(JKind::ArrDeep) => {
            // the list builder asserts one element dtype: empty arrays come
            // back Null-dtype and retype to the column's; a heterogeneous run
            // stringifies every cell to its JSON text
            let mut items: Vec<Option<Series>> = cells
                .iter()
                .map(|c| {
                    c.and_then(|v| v.as_array())
                        .map(|inner| json_elem_series(inner))
                })
                .collect();
            if let Some(dt) = items
                .iter()
                .flatten()
                .map(|s| s.dtype().clone())
                .find(|d| *d != DataType::Null)
            {
                let mut uniform = true;
                for e in items.iter_mut().flatten() {
                    if *e.dtype() == DataType::Null {
                        *e = Series::new_empty("".into(), &dt);
                    } else if *e.dtype() != dt {
                        uniform = false;
                    }
                }
                if !uniform {
                    items = cells
                        .iter()
                        .map(|c| {
                            c.and_then(|v| v.as_array()).map(|inner| {
                                Series::new(
                                    "".into(),
                                    vec![Value::Array(inner.clone()).to_string()],
                                )
                            })
                        })
                        .collect();
                }
            }
            Column::new(name_pl, items)
        }
    };
    cols.push(col);
    Ok(())
}

fn json_elem_series(items: &[serde_json::Value]) -> Series {
    use serde_json::Value;
    let name: PlSmallStr = "".into();
    if items.iter().any(|v| matches!(v, Value::Array(_)))
        && items
            .iter()
            .all(|v| matches!(v, Value::Array(_) | Value::Null))
    {
        let elems: Vec<Option<Series>> = items
            .iter()
            .map(|v| v.as_array().map(|a| json_scalar_series(a.as_slice())))
            .collect();
        let dt = elems.iter().flatten().next().map(|s| s.dtype().clone());
        if let Some(dt) = dt {
            // polars' list builder asserts one element dtype -- a mixed run
            // stringifies everything
            if elems.iter().flatten().all(|s| *s.dtype() == dt) {
                return Series::new(name, elems);
            }
            return Series::new(
                name,
                elems
                    .into_iter()
                    .map(|e| e.and_then(|s| s.cast(&DataType::String).ok()))
                    .collect::<Vec<_>>(),
            );
        }
        return Series::new_empty(name, &DataType::Null);
    }
    json_scalar_series(items)
}

fn json_scalar_series(items: &[serde_json::Value]) -> Series {
    use serde_json::Value;
    let name: PlSmallStr = "".into();
    match merge_kinds(items.iter().filter_map(jkind)) {
        Some(JKind::Int) => Series::new(name, items.iter().map(|v| v.as_i64()).collect::<Vec<_>>()),
        Some(JKind::Float) => {
            Series::new(name, items.iter().map(|v| v.as_f64()).collect::<Vec<_>>())
        }
        Some(JKind::Bool) => {
            Series::new(name, items.iter().map(|v| v.as_bool()).collect::<Vec<_>>())
        }
        _ => Series::new(
            name,
            items
                .iter()
                .map(|v| match v {
                    Value::Null => None,
                    Value::String(s) => Some(s.clone()),
                    other => Some(other.to_string()),
                })
                .collect::<Vec<Option<String>>>(),
        ),
    }
}

/// an instant/duration stored in `tu` units, as plain milliseconds
fn epoch_ms(x: i64, tu: TimeUnit) -> i64 {
    match tu {
        TimeUnit::Nanoseconds => x / 1_000_000,
        TimeUnit::Microseconds => x / 1_000,
        TimeUnit::Milliseconds => x,
    }
}

/// `"s" | "ms" | "us" | "ns"` → the `TimeUnit` polars stores, plus the scale a
/// value in that unit needs ("s" columns rescale into ms).
fn parse_time_unit(u: &str) -> Result<(TimeUnit, i64), MErr> {
    Ok(match u {
        "s" | "sec" | "secs" | "seconds" => (TimeUnit::Milliseconds, 1000),
        "ms" | "millis" | "milliseconds" => (TimeUnit::Milliseconds, 1),
        "us" | "micros" | "microseconds" => (TimeUnit::Microseconds, 1),
        "ns" | "nanos" | "nanoseconds" => (TimeUnit::Nanoseconds, 1),
        other => {
            return Err(format!(
                "unknown time unit {other:?} (expected \"s\", \"ms\", \"us\" or \"ns\")"
            ));
        }
    })
}

/// `df.pull("col")`. Column → mimas `[T]`.
/// `pull(df, name)`. Mimas `pull` is dynamic (`QVal` cells); the typed
/// variant lives in `pull_as`.
pub fn pull(df: &DataFrame, name: impl AsRef<str>) -> Result<Arr<QVal>, MErr> {
    pull_dyn(df, name)
}

pub fn pull_typed<T: FromCell>(df: &DataFrame, name: impl AsRef<str>) -> Result<Arr<T>, MErr> {
    let col =
        df.0.column(name.as_ref())
            .map_err(|e| format!("pull: {e}"))?;
    let s = col.as_materialized_series();
    let mut out = Vec::with_capacity(s.len());
    for v in s.iter() {
        out.push(T::from_cell(&v, name.as_ref())?);
    }
    Ok(Arr::from(out))
}

/// `df.pull("col")` where the element type is dynamic. Every cell becomes
/// a `QVal`. Length/existence checks work; anything else needs typed `pull`.
pub fn pull_dyn(df: &DataFrame, name: impl AsRef<str>) -> Result<Arr<QVal>, MErr> {
    let col =
        df.0.column(name.as_ref())
            .map_err(|e| format!("pull: {e}"))?;
    let s = col.as_materialized_series();
    let mut out = Vec::with_capacity(s.len());
    for v in s.iter() {
        out.push(q_cell(&v)?);
    }
    Ok(Arr::from(out))
}

/// `AnyValue` → `QVal`, mirroring `cell_val`'s conversions. A datetime is
/// its epoch milliseconds, a date/time its rendered text, a duration its
/// seconds, a list a `QVal::Arr`.
fn q_cell(v: &AnyValue) -> Result<QVal, MErr> {
    Ok(match v {
        AnyValue::Null => QVal::Null,
        AnyValue::Boolean(b) => QVal::Bool(*b),
        AnyValue::Int8(x) => QVal::Int(*x as i64),
        AnyValue::Int16(x) => QVal::Int(*x as i64),
        AnyValue::Int32(x) => QVal::Int(*x as i64),
        AnyValue::Int64(x) => QVal::Int(*x),
        AnyValue::UInt8(x) => QVal::Int(*x as i64),
        AnyValue::UInt16(x) => QVal::Int(*x as i64),
        AnyValue::UInt32(x) => QVal::Int(*x as i64),
        AnyValue::UInt64(x) => QVal::Int(i64::try_from(*x).unwrap_or(i64::MAX)),
        AnyValue::Float32(x) => QVal::Float(*x as f64),
        AnyValue::Float64(x) => QVal::Float(*x),
        AnyValue::String(x) => QVal::Str(x.to_string()),
        AnyValue::StringOwned(x) => QVal::Str(x.to_string()),
        AnyValue::Datetime(x, tu, _) | AnyValue::DatetimeOwned(x, tu, _) => {
            QVal::Int(epoch_ms(*x, *tu))
        }
        AnyValue::Date(_) | AnyValue::Time(_) => QVal::Str(v.to_string()),
        AnyValue::Duration(x, tu) => QVal::Float(epoch_ms(*x, *tu) as f64 / 1000.0),
        AnyValue::List(s) | AnyValue::Array(s, _) => QVal::Arr(
            s.iter()
                .map(|cell| q_cell(&cell))
                .collect::<Result<_, MErr>>()?,
        ),
        other => return Err(format!("pull: unsupported dtype ({other:?})")),
    })
}

/// `AnyValue` → scalar, mirroring `cell_val`'s conversions.
pub trait FromCell: Sized + Clone {
    fn from_cell(v: &AnyValue, col: &str) -> Result<Self, MErr>;
}
impl FromCell for i64 {
    fn from_cell(v: &AnyValue, col: &str) -> Result<Self, MErr> {
        Ok(match v {
            AnyValue::Int8(x) => *x as i64,
            AnyValue::Int16(x) => *x as i64,
            AnyValue::Int32(x) => *x as i64,
            AnyValue::Int64(x) => *x,
            AnyValue::UInt8(x) => *x as i64,
            AnyValue::UInt16(x) => *x as i64,
            AnyValue::UInt32(x) => *x as i64,
            AnyValue::UInt64(x) => {
                i64::try_from(*x).map_err(|_| format!("pull: {x} overflows int"))?
            }
            AnyValue::Datetime(x, tu, _) | AnyValue::DatetimeOwned(x, tu, _) => epoch_ms(*x, *tu),
            _ => return Err(format!("pull: column {col:?} isn't int ({v:?})")),
        })
    }
}
impl FromCell for f64 {
    fn from_cell(v: &AnyValue, col: &str) -> Result<Self, MErr> {
        Ok(match v {
            AnyValue::Float32(x) => *x as f64,
            AnyValue::Float64(x) => *x,
            AnyValue::Int64(x) => *x as f64,
            AnyValue::Duration(x, tu) => epoch_ms(*x, *tu) as f64 / 1000.0,
            _ => return Err(format!("pull: column {col:?} isn't float ({v:?})")),
        })
    }
}
impl FromCell for String {
    fn from_cell(v: &AnyValue, col: &str) -> Result<Self, MErr> {
        Ok(match v {
            AnyValue::String(x) => x.to_string(),
            AnyValue::StringOwned(x) => x.to_string(),
            AnyValue::Date(_) | AnyValue::Time(_) => v.to_string(),
            _ => return Err(format!("pull: column {col:?} isn't str ({v:?})")),
        })
    }
}
impl FromCell for bool {
    fn from_cell(v: &AnyValue, col: &str) -> Result<Self, MErr> {
        Ok(match v {
            AnyValue::Boolean(x) => *x,
            _ => return Err(format!("pull: column {col:?} isn't bool ({v:?})")),
        })
    }
}
impl<T: FromCell> FromCell for Option<T> {
    fn from_cell(v: &AnyValue, col: &str) -> Result<Self, MErr> {
        if matches!(v, AnyValue::Null) {
            return Ok(None);
        }
        T::from_cell(v, col).map(Some)
    }
}

// -- `query { }` verbs (parser-lowered `__q_*` calls) -------------------------

pub fn __q_col(name: impl AsRef<str>) -> PlExpr {
    PlExpr(pl_col(name.as_ref()))
}

/// `count()` with no args → row count.
pub fn __q_n() -> PlExpr {
    PlExpr(len())
}

/// `name = expr` inside `derive`/`aggregate`. Alias a computed column.
pub fn __q_named(v: impl Into<QVal>, name: impl AsRef<str>) -> PlExpr {
    PlExpr(v.into().expr().expect("__q_named").alias(name.as_ref()))
}

/// `sum(x)`, `mean(x)`, `contains(x, "a")` …, `arg` is the optional extra.
pub fn __q_apply(v: impl Into<QVal>, func: impl AsRef<str>, arg: impl Into<QVal>) -> PlExpr {
    let e = v.into().expr().expect("__q_apply");
    let func = func.as_ref();
    let arg = arg.into();
    let out = match func {
        "sum" => e.sum(),
        "mean" | "average" => e.mean(),
        "median" | "unweighted_median" => e.median(),
        "min" => e.min(),
        "max" => e.max(),
        "count" => e.count(),
        "n_unique" => e.n_unique(),
        "first" => e.first(),
        "last" => e.last(),
        lina::library::zset::POSITIVE => lina::library::zset::positive(e),
        lina::library::zset::MEDIAN => lina::library::zset::weighted_median(e),
        "is_null" => e.is_null(),
        "is_not_null" => e.is_not_null(),
        "to_upper" => e.str().to_uppercase(),
        "to_lower" => e.str().to_lowercase(),
        "len" => e.str().len_chars(),
        "contains" => e
            .str()
            .contains_literal(pl_lit(arg.text().expect("contains").to_string())),
        "starts_with" => e
            .str()
            .starts_with(pl_lit(arg.text().expect("starts_with").to_string())),
        "ends_with" => e
            .str()
            .ends_with(pl_lit(arg.text().expect("ends_with").to_string())),
        "fill_null" => e.fill_null(arg.expr().expect("fill_null")),
        "cast_int" => e.cast(DataType::Int64),
        "cast_float" => e.cast(DataType::Float64),
        "cast_str" => e.cast(DataType::String),
        "lag" | "lead" | "difference" => {
            let n = match arg {
                QVal::Null => 1,
                QVal::Int(i) => i,
                _ => panic!("{func} takes an optional int step"),
            };
            if func == "lag" {
                e.shift(pl_lit(n))
            } else if func == "lead" {
                e.shift(pl_lit(-n))
            } else {
                e.diff(pl_lit(n), polars::series::ops::NullBehavior::Ignore)
            }
        }
        "eq" => e.eq(arg.expr().expect("eq")),
        "neq" => e.neq(arg.expr().expect("neq")),
        "abs" => e.abs(),
        "floor" => e.floor(),
        "ceil" => e.ceil(),
        "round" => e.dt().round(pl_lit(arg.text().expect("round").to_string())),
        "to_datetime" => {
            let (tu, scale) =
                parse_time_unit(arg.text().expect("to_datetime")).expect("to_datetime");
            let e = if scale == 1 { e } else { e * pl_lit(scale) };
            e.cast(DataType::Datetime(tu, None))
        }
        "epoch_ms" => e.dt().timestamp(TimeUnit::Milliseconds),
        "year" => e.dt().year(),
        "month" => e.dt().month(),
        "day" => e.dt().day(),
        "hour" => e.dt().hour(),
        "minute" => e.dt().minute(),
        "second" => e.dt().second(),
        "weekday" => e.dt().weekday(),
        "ordinal_day" => e.dt().ordinal_day(),
        "days_in_month" => e.dt().days_in_month(),
        "date" => e.dt().date(),
        "month_start" => e.dt().month_start(),
        "month_end" => e.dt().month_end(),
        "strftime" => e.dt().strftime(arg.text().expect("strftime")),
        "truncate" => e
            .dt()
            .truncate(pl_lit(arg.text().expect("truncate").to_string())),
        "list_len" => e.list().len(),
        "list_get" => {
            let QVal::Int(i) = arg else {
                panic!("list_get takes an int index");
            };
            e.list().get(pl_lit(i), true)
        }
        "list_first" => e.list().first(),
        "list_last" => e.list().last(),
        "list_sum" => e.list().sum(),
        "list_mean" => e.list().mean(),
        "explode" => e.explode(ExplodeOptions {
            empty_as_null: true,
            keep_nulls: true,
        }),
        "is_in" => {
            let QVal::Arr(items) = arg else {
                panic!("is_in needs a list of values");
            };
            let mut out = pl_lit(false);
            for v in items {
                out = out.or(e.clone().eq(v.expr().expect("is_in item")));
            }
            out
        }
        other => panic!("unknown column function `{other}`"),
    };
    PlExpr(out)
}

/// `if c { a } else { b }` inside a query.
pub fn __q_when(
    cond: impl Into<QVal>,
    then: impl Into<QVal>,
    otherwise: impl Into<QVal>,
) -> PlExpr {
    PlExpr(
        pl_when(cond.into().expr().expect("__q_when cond"))
            .then(then.into().expr().expect("__q_when then"))
            .otherwise(otherwise.into().expr().expect("__q_when else")),
    )
}

/// `$` escape, `q_lower` unwraps it inside `query {}`; reaching this is a bug.
pub fn __q_splice(_v: impl Into<QVal>) -> QVal {
    panic!("`$` names an outside value only inside `query {{ … }}`")
}

pub fn __q_filter(df: &DataFrame, pred: impl Into<QVal>) -> DataFrame {
    q_run(
        df.0.clone()
            .lazy()
            .filter(pred.into().expr().expect("__q_filter")),
    )
}

/// `derive x = e, y = f`, `with_columns`.
pub fn __q_mutate(df: &DataFrame, exprs: &Arr<PlExpr>) -> DataFrame {
    q_run(
        df.0.clone()
            .lazy()
            .with_columns(exprs.iter().cloned().map(|e| e.0).collect::<Vec<_>>()),
    )
}

pub fn __q_select(df: &DataFrame, names: &Arr<String>) -> DataFrame {
    q_run(
        df.0.clone()
            .lazy()
            .select(names.iter().map(|n| pl_col(n.as_str())).collect::<Vec<_>>()),
    )
}

pub fn __q_sort(df: &DataFrame, names: &Arr<String>, descending: &Arr<bool>) -> DataFrame {
    let opts = SortMultipleOptions::new()
        .with_order_descending_multi(descending.iter().copied().collect::<Vec<_>>());
    DataFrame(
        df.0.sort(names.iter().cloned().collect::<Vec<_>>(), opts)
            .expect("__q_sort"),
    )
}

pub fn __q_take(df: &DataFrame, n: i64) -> DataFrame {
    DataFrame(df.0.head(Some(n.max(0) as usize)))
}

pub fn __q_group(df: &DataFrame, names: &Arr<String>) -> GroupBy {
    GroupBy(
        df.0.clone()
            .lazy()
            .group_by(names.iter().map(|n| pl_col(n.as_str())).collect::<Vec<_>>()),
    )
}

pub fn __q_agg(gb: &GroupBy, aggs: &Arr<PlExpr>) -> DataFrame {
    q_run(
        gb.0.clone()
            .agg(aggs.iter().cloned().map(|e| e.0).collect::<Vec<_>>()),
    )
}

pub fn __q_rename(df: &DataFrame, from: impl AsRef<str>, to: impl AsRef<str>) -> DataFrame {
    let mut out = df.0.clone();
    out.rename(from.as_ref(), to.as_ref().into())
        .expect("__q_rename");
    DataFrame(out)
}

pub fn __q_distinct(df: &DataFrame, names: &Arr<String>, keep: impl AsRef<str>) -> DataFrame {
    use lina::library::zset::{Keep, unique_by};
    let subset: Vec<String> = names.iter().cloned().collect();
    let keep = Keep::of_arg(keep.as_ref()).expect("__q_distinct");
    DataFrame(unique_by(&df.0, &subset, keep).expect("__q_distinct"))
}

pub fn __q_join(
    df: &DataFrame,
    other: &DataFrame,
    on: &Arr<String>,
    how: impl AsRef<str>,
) -> DataFrame {
    let join_type = match how.as_ref() {
        "inner" => JoinType::Inner,
        "left" => JoinType::Left,
        "right" => JoinType::Right,
        "full" | "outer" => JoinType::Full,
        other => panic!("unknown join type {other:?}"),
    };
    let keys: Vec<_> = on.iter().map(|n| pl_col(n.as_str())).collect();
    q_run(
        df.0.clone()
            .lazy()
            .join(
                other.0.clone().lazy(),
                keys.clone(),
                keys,
                JoinArgs::new(join_type),
            )
            .expect("__q_join"),
    )
}

// -- `query z { … }`: the Z-set verbs ----------------------------------------
//
// The same frame transforms the VM natives run (`lina::library::zset`), so
// a generated page and a VM page agree row for row and weight for weight.

pub fn __z_in(df: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::weigh(&df.0).expect("__z_in"))
}

pub fn __z_cons(df: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::consolidate(&df.0).expect("__z_cons"))
}

pub fn __z_distinct(df: &DataFrame, names: &Arr<String>, keep: impl AsRef<str>) -> DataFrame {
    use lina::library::zset::{Keep, distinct};
    let names: Vec<String> = names.iter().cloned().collect();
    let keep = Keep::of_arg(keep.as_ref()).expect("__z_distinct");
    DataFrame(distinct(&df.0, &names, keep).expect("__z_distinct"))
}

pub fn __z_join(
    df: &DataFrame,
    other: &DataFrame,
    on: &Arr<String>,
    how: impl AsRef<str>,
) -> DataFrame {
    let how = how.as_ref();
    let kind = lina::library::zset::join_type(how)
        .unwrap_or_else(|| panic!("unknown join type {how:?}"));
    let on: Vec<String> = on.iter().cloned().collect();
    DataFrame(lina::library::zset::join(&df.0, &other.0, &on, kind).expect("__z_join"))
}

/// `changes(new, old)`. What changed from `old` to `new`, as a Z-set.
pub fn changes(new: &DataFrame, old: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::changes(&new.0, &old.0).expect("changes"))
}

/// `z1 + z2`. Both frames as Z-sets, the weights of equal rows added.
impl std::ops::Add for &DataFrame {
    type Output = DataFrame;
    fn add(self, other: &DataFrame) -> DataFrame {
        DataFrame(lina::library::zset::add(&self.0, &other.0).expect("+"))
    }
}

/// `z1 - z2`. The same as `+`, with `z2`'s weights negated.
impl std::ops::Sub for &DataFrame {
    type Output = DataFrame;
    fn sub(self, other: &DataFrame) -> DataFrame {
        DataFrame(lina::library::zset::sub(&self.0, &other.0).expect("-"))
    }
}

impl std::ops::Add for DataFrame {
    type Output = DataFrame;
    fn add(self, other: DataFrame) -> DataFrame {
        &self + &other
    }
}

/// `-z`. Every weight negated: the change undone.
impl std::ops::Neg for &DataFrame {
    type Output = DataFrame;
    fn neg(self) -> DataFrame {
        DataFrame(lina::library::zset::negate(&self.0).expect("-z"))
    }
}

impl std::ops::Neg for DataFrame {
    type Output = DataFrame;
    fn neg(self) -> DataFrame {
        -&self
    }
}

/// `z * k`. Every weight times `k`: the change applied `k` times.
impl std::ops::Mul<i64> for &DataFrame {
    type Output = DataFrame;
    fn mul(self, k: i64) -> DataFrame {
        DataFrame(lina::library::zset::scale(&self.0, k).expect("k * z"))
    }
}

impl std::ops::Mul<i64> for DataFrame {
    type Output = DataFrame;
    fn mul(self, k: i64) -> DataFrame {
        &self * k
    }
}

/// `k * z`. The same as `z * k`.
impl std::ops::Mul<&DataFrame> for i64 {
    type Output = DataFrame;
    fn mul(self, z: &DataFrame) -> DataFrame {
        z * self
    }
}

impl std::ops::Mul<DataFrame> for i64 {
    type Output = DataFrame;
    fn mul(self, z: DataFrame) -> DataFrame {
        &z * self
    }
}

/// `z.added()`. The positive part of a Z-set, at its weights.
pub fn added(z: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::added(&z.0).expect("added"))
}

/// `z.removed()`. The negative part of a Z-set, at positive weights.
pub fn removed(z: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::removed(&z.0).expect("removed"))
}

/// `z.size()`. The sum of the absolute weights.
pub fn size(z: &DataFrame) -> i64 {
    lina::library::zset::size(&z.0).expect("size")
}

/// `z.unweighted()`. The rows of positive weight, each once, with no `w`.
pub fn unweighted(z: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::unweighted(&z.0).expect("unweighted"))
}

/// `z.as_set()`. Presence: the rows of positive weight, weight `true`.
pub fn as_set(z: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::as_set(&z.0).expect("as_set"))
}

/// `zs.integrate()`. The running sums of a list of Z-sets (DBSP's I).
pub fn integrate(zs: &Arr<DataFrame>) -> Arr<DataFrame> {
    let frames: Vec<_> = zs.iter().map(|z| z.0.clone()).collect();
    let out = lina::library::zset::integrate(&frames).expect("integrate");
    out.into_iter().map(DataFrame).collect()
}

/// `zs.delay()`. The list one step late, from the empty Z-set (DBSP's z⁻¹).
pub fn delay(zs: &Arr<DataFrame>) -> Arr<DataFrame> {
    let frames: Vec<_> = zs.iter().map(|z| z.0.clone()).collect();
    let out = lina::library::zset::delay(&frames).expect("delay");
    out.into_iter().map(DataFrame).collect()
}

/// `zs.differentiate()`. Each Z-set minus the one before it (DBSP's D).
pub fn differentiate(zs: &Arr<DataFrame>) -> Arr<DataFrame> {
    let frames: Vec<_> = zs.iter().map(|z| z.0.clone()).collect();
    let out = lina::library::zset::differentiate(&frames).expect("differentiate");
    out.into_iter().map(DataFrame).collect()
}

/// `a ⋈ b`, `a.natural_join(b)`. The Z-set join on every column both
/// tables have except `w`, weights multiplied.
pub fn natural_join(a: &DataFrame, b: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::natural_join(&a.0, &b.0).expect("natural_join"))
}

/// `a == b`. Two Z-sets (an integer `w` each) are equal as Z-sets,
/// whatever their row order. Any other pair compares the rows in order,
/// as the VM does.
/// Two kinds that do not meet (a Z-set and a plain table) panic with the
/// message the VM raises.
impl PartialEq for DataFrame {
    fn eq(&self, other: &DataFrame) -> bool {
        match lina::library::zset::frame_eq(&self.0, &other.0) {
            Ok(Some(same)) => same,
            Ok(None) => self.0.equals_missing(&other.0),
            Err(msg) => panic!("{msg}"),
        }
    }
}

/// `z.weighted()`. Real weights; nothing is lost.
pub fn weighted(z: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::weighted(&z.0).expect("weighted"))
}

/// `w.counts()`. Whole-number weights; a weight that is not whole panics.
pub fn counts(z: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::counts(&z.0).expect("counts"))
}

/// `z.expand()`. A plain table, each row repeated by its count.
pub fn expand(z: &DataFrame) -> DataFrame {
    DataFrame(lina::library::zset::expand(&z.0).expect("expand"))
}

/// `z.weights_as(name)`. A plain table with the weights in a column.
pub fn weights_as(z: &DataFrame, name: impl AsRef<str>) -> DataFrame {
    DataFrame(lina::library::zset::weights_as(&z.0, name.as_ref()).expect("weights_as"))
}

impl std::ops::Sub for DataFrame {
    type Output = DataFrame;
    fn sub(self, other: DataFrame) -> DataFrame {
        &self - &other
    }
}

// -- tidyr-style eager API (`df |> filter(…)`) -------------------------------
//
// `|>` lowers to an ordinary call, `df |> filter(pred)` emits
// `filter(&df, &pred)`, so these live here beside the `__q_*` verbs and
// arrive in generated scope through `use crate::pl::*`. `Expr` is the type
// name mimas annotations expect (`let e: Expr`).

pub use PlExpr as Expr;

/// `col("name")`. A column reference.
pub fn col(name: impl AsRef<str>) -> PlExpr {
    __q_col(name)
}

/// `n()`. Row count inside `agg`.
pub fn n() -> PlExpr {
    __q_n()
}

/// `lit(x)`. A scalar promoted into expression space.
pub fn lit(v: impl Into<QVal>) -> PlExpr {
    PlExpr(v.into().expr().expect("lit"))
}

/// `when(c, t, f)`. A conditional column.
pub fn when(c: &PlExpr, t: &PlExpr, f: &PlExpr) -> PlExpr {
    PlExpr(
        pl_when(c.0.clone())
            .then(t.0.clone())
            .otherwise(f.0.clone()),
    )
}

/// `e.alias("n")` → `mrt::alias(&e, "n")`.
pub fn alias(e: &PlExpr, name: impl AsRef<str>) -> PlExpr {
    PlExpr(e.0.clone().alias(name.as_ref()))
}

/// `e.sum()` / `e.mean()`. Aggregate column fns arriving as flat calls.
pub fn sum(e: &PlExpr) -> PlExpr {
    PlExpr(e.0.clone().sum())
}
pub fn mean(e: &PlExpr) -> PlExpr {
    PlExpr(e.0.clone().mean())
}
pub fn diff(e: &PlExpr, n: i64) -> PlExpr {
    PlExpr(
        e.0.clone()
            .diff(pl_lit(n), polars::series::ops::NullBehavior::Ignore),
    )
}
pub fn shift(e: &PlExpr, n: i64) -> PlExpr {
    PlExpr(e.0.clone().shift(pl_lit(n)))
}

/// `df |> filter(pred)`. Run the lazy filter eagerly.
pub fn filter(df: &DataFrame, pred: &PlExpr) -> Result<DataFrame, MErr> {
    Ok(q_run(df.0.clone().lazy().filter(pred.0.clone())))
}

/// `df |> mutate([exprs])`, `with_columns`.
pub fn mutate(df: &DataFrame, exprs: &Arr<PlExpr>) -> Result<DataFrame, MErr> {
    Ok(q_run(df.0.clone().lazy().with_columns(
        exprs.iter().cloned().map(|e| e.0).collect::<Vec<_>>(),
    )))
}

/// `df |> arrange([names], [descending])`, sort.
pub fn arrange(
    df: &DataFrame,
    names: &Arr<String>,
    descending: &Arr<bool>,
) -> Result<DataFrame, MErr> {
    Ok(__q_sort(df, names, descending))
}

/// `df.head(n)`. The first `n` rows. Headless twin of the library
/// method; rustgen emits `mrt::head(&df, n)` for `.head(..)` calls.
pub fn head(df: &DataFrame, n: i64) -> DataFrame {
    __q_take(df, n)
}

/// `df.tail(n)`. The last `n` rows.
pub fn tail(df: &DataFrame, n: i64) -> DataFrame {
    DataFrame(df.0.tail(Some(n.max(0) as usize)))
}

/// `df.take(n)`. The first `n` rows; the domain name for `head`.
pub fn take(df: &DataFrame, n: i64) -> DataFrame {
    __q_take(df, n)
}

/// `df.slice(offset, len)`. A row window.
pub fn slice(df: &DataFrame, offset: i64, len: i64) -> DataFrame {
    DataFrame(df.0.slice(offset, len.max(0) as usize))
}

/// `df |> group_by([names])`. A lazy group-by handle.
pub fn group_by(df: &DataFrame, names: &Arr<String>) -> GroupBy {
    __q_group(df, names)
}

/// `gb |> agg([exprs])`. Fold each group.
pub fn agg(gb: &GroupBy, exprs: &Arr<PlExpr>) -> Result<DataFrame, MErr> {
    Ok(__q_agg(gb, exprs))
}

/// `df.col_names()`. Column names as `[str]`.
pub fn col_names(df: &DataFrame) -> Arr<String> {
    df.0.get_column_names()
        .iter()
        .map(|n| n.as_str().to_string())
        .collect()
}

/// `df.rows()`. Every row as a record: an instance of the declared struct
/// whose fields match the frame's columns, filled by name. `T: FromRow` is
/// emitted per page-struct by the transpiler.
pub fn rows<T: FromRow + Clone>(df: &DataFrame) -> Result<Arr<T>, MErr> {
    let n = df.0.height();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(T::from_row(df, i)?);
    }
    Ok(Arr::from(out))
}

/// Record materialization for `df.rows()`. The transpiler emits an impl
/// per page struct, mapping column names to fields.
pub trait FromRow: Sized {
    fn from_row(df: &DataFrame, i: usize) -> Result<Self, MErr>;
}

/// Field extraction for generated `FromRow` impls: column `name`, row `i`.
pub fn cell<T: FromCell>(df: &DataFrame, name: &str, i: usize) -> Result<T, MErr> {
    let col = df.0.column(name).map_err(|e| format!("rows: {e}"))?;
    let s = col.as_materialized_series();
    if i >= s.len() {
        return Err(format!("rows: index {i} out of bounds ({} rows)", s.len()));
    }
    let v = s.get(i).map_err(|e| format!("rows: {e}"))?;
    T::from_cell(&v, name)
}

/// `df.transpose()`. Flip rows/columns.
pub fn transpose(df: &DataFrame) -> Result<DataFrame, MErr> {
    df.0.clone()
        .transpose(None, None)
        .map(DataFrame)
        .map_err(|e| format!("transpose: {e}"))
}

/// `df.pull_as("col", "s")`. Dynamic pull with a declared unit; headless
/// treats the unit as advisory and returns `QVal`s.
pub fn pull_as(
    df: &DataFrame,
    name: impl AsRef<str>,
    _unit: impl AsRef<str>,
) -> Result<Arr<QVal>, MErr> {
    pull_dyn(df, name)
}

/// `df.as_str()` reaches `mrt::vstr`. The frame's display form.
impl std::fmt::Display for DataFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

// -- `{col: [v, …]}` table literals ------------------------------------------

/// `__table_new()`. An empty frame to thread `__table_col` through.
pub fn __table_new() -> DataFrame {
    DataFrame(polars::frame::DataFrame::empty())
}

/// `__table_col(df, "name", [v, …])`. Append a column. `T` is the cell
/// type the literal's array carries.
pub trait ColElem: Clone {
    fn to_column(name: PlSmallStr, vals: Arr<Self>) -> Column;
}
macro_rules! colelem {
    ($t:ty) => {
        impl ColElem for $t {
            fn to_column(name: PlSmallStr, vals: Arr<Self>) -> Column {
                Column::new(name, vals.into_iter().collect::<Vec<Self>>())
            }
        }
    };
}
colelem!(i64);
colelem!(f64);
colelem!(bool);
colelem!(String);
impl ColElem for QVal {
    fn to_column(name: PlSmallStr, vals: Arr<Self>) -> Column {
        let mut vs = Vec::with_capacity(vals.len());
        for v in &vals {
            vs.push(match v {
                QVal::Int(i) => i.to_string(),
                QVal::Float(f) => f.to_string(),
                QVal::Bool(b) => b.to_string(),
                QVal::Str(s) => s.clone(),
                other => format!("{other:?}"),
            });
        }
        Column::new(name, vs)
    }
}
pub fn __table_col<T: ColElem>(df: &DataFrame, name: impl AsRef<str>, vals: Arr<T>) -> DataFrame {
    let mut out = df.0.clone();
    out.with_column(T::to_column(name.as_ref().into(), vals))
        .expect("__table_col");
    DataFrame(out)
}

#[cfg(test)]
mod store_tests {
    use super::*;

    // r[verify data.store.codec]
    #[test]
    fn a_segment_reads_back_exactly() {
        let header = "id\tat\tby\tnote";
        let rows: Vec<String> = (0..700)
            .map(|i| format!("{i:03}\t1795{i:06}\t@b{}\t{}", i % 5, if i % 3 == 0 { "" } else { "a, b" }))
            .collect();
        let bytes = rows_to_parquet(header, &rows).unwrap();
        assert_eq!(parquet_to_rows(&bytes, '\t').unwrap(), rows);
        // smaller than the text it holds
        let text: usize = rows.iter().map(|r| r.len() + 1).sum();
        assert!(bytes.len() < text, "{} bytes of parquet vs {} of text", bytes.len(), text);
    }

    #[test]
    fn quoted_fields_keep_their_commas_and_read_back_byte_for_byte() {
        let header = "id,at,from,card,act,head";
        let rows = vec![
            r###"633,1795180688093,"@devon-2","e8781d6c","post","## take 🚪/mirror-names — @devon-2, 55cr (auto:true)""###.to_string(),
            r###"634,1795180690000,"@moose","","skip","say ""hi"", twice""###.to_string(),
        ];
        assert_eq!(table_split(&rows[0], ',').len(), 6);
        assert_eq!(table_unquote(table_split(&rows[1], ',')[5]), r#"say "hi", twice"#);
        let bytes = rows_to_parquet(header, &rows).unwrap();
        assert_eq!(parquet_to_rows(&bytes, ',').unwrap(), rows);
    }

    #[test]
    fn comma_tables_and_repeated_names() {
        let rows = vec!["1,x,x".to_string(), "02,y,".to_string()];
        let bytes = rows_to_parquet("n,v,v", &rows).unwrap();
        assert_eq!(parquet_to_rows(&bytes, table_sep("n,v,v")).unwrap(), rows);
        assert!(rows_to_parquet("n,v", &["1,2,3".to_string()]).is_err());
    }
}
