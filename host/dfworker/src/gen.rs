//! `memex-df gen` — the synthetic `id,city,qty,price,day` table (the
//! closed-form rows of literate-streamtab's `synth` module) in K shards.
//! Each shard sits in a hive-style `day=<first day of the shard>` directory,
//! so a spec may declare `partition_cols: ["day"]` and get real pruning.

use std::io::Write;
use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, Int64Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use literate_streamtab::synth;

use crate::{cli::Args, spec::hex, Fail, R};

pub const SHARD_COLS: &[&str] = &["id", "city", "qty", "price", "day"];

pub fn synth_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("city", DataType::Utf8, false),
        Field::new("qty", DataType::Int64, false),
        Field::new("price", DataType::Float64, false),
        Field::new("day", DataType::Utf8, false),
    ]))
}

/// Row `r` as typed values (matching the text of `synth::row`).
fn price(r: u64) -> f64 {
    let c = synth::price_cents(r);
    format!("{}.{:02}", c / 100, c % 100).parse().unwrap()
}

pub fn cmd_gen(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let rows = args.req("rows")?.parse::<u64>().map_err(|_| Fail::usage("--rows is not a number"))?;
    let shards = args.opt_u64("shards")?.unwrap_or(1).max(1);
    let format = args.opt("format")?.unwrap_or_else(|| "ndjson".to_string());
    let out = args.req("out")?;
    let out_dir = std::path::PathBuf::from(&out);
    std::fs::create_dir_all(&out_dir)?;

    let mut bytes = 0u64;
    for s in 0..shards {
        let lo = s * rows / shards;
        let hi = (s + 1) * rows / shards;
        let dir = out_dir.join(format!("day={}", synth::day(lo)));
        std::fs::create_dir_all(&dir)?;
        let ext = match format.as_str() {
            "csv" => "csv",
            "ndjson" => "jsonl",
            "parquet" => "parquet",
            other => return Err(Fail::usage(format!("--format {other}: want ndjson|parquet|csv"))),
        };
        let path = dir.join(format!("part-{s:04}.{ext}"));
        bytes += write_shard(&path, lo, hi, &format)?;
    }
    println!("{}", serde_json::json!({"rows": rows, "files": shards, "bytes": bytes}));
    Ok(())
}

fn write_shard(path: &std::path::Path, lo: u64, hi: u64, format: &str) -> R<u64> {
    match format {
        "csv" => {
            let mut buf = Vec::with_capacity(((hi - lo) as usize) * 40 + 32);
            buf.extend_from_slice(synth::HEADER.as_bytes());
            buf.push(b'\n');
            for r in lo..hi {
                synth::push_row(&mut buf, r);
            }
            write_tmp(path, &buf)
        }
        "ndjson" => {
            let mut buf = Vec::with_capacity(((hi - lo) as usize) * 64);
            for r in lo..hi {
                let c = synth::price_cents(r);
                let _ = writeln!(
                    buf,
                    "{{\"id\":{r},\"city\":\"{}\",\"qty\":{},\"price\":{}.{:02},\"day\":\"{}\"}}",
                    synth::city(r),
                    synth::qty(r),
                    c / 100,
                    c % 100,
                    synth::day(r)
                );
            }
            write_tmp(path, &buf)
        }
        "parquet" => write_parquet(path, lo, hi),
        _ => unreachable!(),
    }
}

/// Write to `path.tmp` then rename: a finished file is the only kind a
/// reader ever sees.
fn write_tmp(path: &std::path::Path, bytes: &[u8]) -> R<u64> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(bytes.len() as u64)
}

fn write_parquet(path: &std::path::Path, lo: u64, hi: u64) -> R<u64> {
    const STEP: u64 = 8192;
    let schema = synth_schema();
    let tmp = path.with_extension("parquet.tmp");
    let f = std::fs::File::create(&tmp)?;
    let mut w = parquet::arrow::ArrowWriter::try_new(f, schema.clone(), None)?;
    let mut r = lo;
    while r < hi {
        let end = (r + STEP).min(hi);
        let n = (end - r) as usize;
        let mut id = Vec::with_capacity(n);
        let mut city = Vec::with_capacity(n);
        let mut qty = Vec::with_capacity(n);
        let mut price_v = Vec::with_capacity(n);
        let mut day = Vec::with_capacity(n);
        for i in r..end {
            id.push(i as i64);
            city.push(synth::city(i));
            qty.push(synth::qty(i) as i64);
            price_v.push(price(i));
            day.push(synth::day(i));
        }
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                Arc::new(Int64Array::from(id)) as ArrayRef,
                Arc::new(StringArray::from(city)),
                Arc::new(Int64Array::from(qty)),
                Arc::new(Float64Array::from(price_v)),
                Arc::new(StringArray::from(day)),
            ],
        )?;
        w.write(&batch)?;
        r = end;
    }
    w.close()?;
    let len = std::fs::metadata(&tmp)?.len();
    std::fs::rename(&tmp, path)?;
    Ok(len)
}

/// The blake3 of every generated file, for tests.
#[allow(dead_code)]
pub fn shard_hashes(out_dir: &std::path::Path) -> Vec<String> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(out_dir).into_iter().flatten().filter_map(|e| e.ok()) {
        if e.path().is_dir() {
            for f in std::fs::read_dir(e.path()).into_iter().flatten().filter_map(|e| e.ok()) {
                if f.path().is_file() {
                    v.push(hex(blake3::hash(&std::fs::read(f.path()).unwrap()).as_bytes()));
                }
            }
        }
    }
    v
}
