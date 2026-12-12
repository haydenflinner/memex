//! `memex-df sql --table NAME=URI … --sql TEXT [--out FILE] [--limit N]` —
//! a one-shot local query over files. Used by tools and the trace queries.

use std::sync::Arc;

use datafusion::datasource::file_format::FileFormat;
use datafusion::datasource::listing::ListingOptions;
use datafusion::prelude::*;

use crate::{arrowio, cli::Args, Fail, R};

/// Format objects for a URI by extension (or an explicit spec format name).
pub fn format_for(format: &str, uri_hint: &str) -> R<Arc<dyn FileFormat>> {
    let f = if format.is_empty() {
        let u = uri_hint.to_ascii_lowercase();
        if u.ends_with(".parquet") || u.ends_with(".parquet/") || u.contains(".parquet/") {
            "parquet"
        } else if u.ends_with(".csv") || u.ends_with(".csv.gz") || u.ends_with(".csv.zst") {
            "csv"
        } else if u.ends_with(".jsonl") || u.ends_with(".ndjson") || u.ends_with(".jsonl.gz") || u.ends_with(".jsonl.zst") || u.ends_with(".jsonl.bz2") {
            "ndjson"
        } else if u.ends_with(".arrow") || u.ends_with(".ipc") || u.ends_with(".feather") {
            "arrow"
        } else {
            return Err(Fail::usage(format!("cannot guess the format of {uri_hint}; use a named format")));
        }
    } else {
        format
    };
    match f {
        "parquet" => Ok(Arc::new(datafusion::datasource::file_format::parquet::ParquetFormat::default())),
        "csv" => Ok(Arc::new(datafusion::datasource::file_format::csv::CsvFormat::default().with_has_header(true))),
        "ndjson" | "json" | "jsonl" => Ok(Arc::new(datafusion::datasource::file_format::json::JsonFormat::default())),
        "arrow" | "ipc" => Ok(Arc::new(datafusion_datasource_arrow::file_format::ArrowFormat::default())),
        other => Err(Fail::usage(format!("format {other}: want ndjson|parquet|csv|arrow"))),
    }
}

/// Run a prepared session to its end: execute each output partition of the
/// plan in order on the current-thread runtime.
pub async fn collect_plan(
    plan: Arc<dyn datafusion::physical_plan::ExecutionPlan>,
    ctx: Arc<datafusion::execution::TaskContext>,
) -> datafusion::error::Result<Vec<arrow::record_batch::RecordBatch>> {
    use futures::StreamExt;
    let mut out = Vec::new();
    for p in 0..plan.properties().output_partitioning().partition_count() {
        let mut stream = plan.execute(p, ctx.clone())?;
        while let Some(b) = stream.next().await {
            out.push(b?);
        }
    }
    Ok(out)
}

/// The current-thread runtime every command builds. No environment reads.
pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().expect("tokio runtime")
}

pub fn cmd_sql(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let sql = args.req("sql")?;
    let tables = args.opts.get("table").cloned().unwrap_or_default();
    let out = args.opt("out")?;
    let limit = args.opt_usize("limit")?;
    runtime().block_on(async move {
        let ctx = session(1, None, 0)?;
        for t in &tables {
            let tv = t.to_str().ok_or_else(|| Fail::usage("--table is not utf-8"))?;
            let (name, uri) = tv.split_once('=').ok_or_else(|| Fail::usage(format!("--table wants NAME=URI, got {tv}")))?;
            register_uri(&ctx, name, &[uri.to_string()], "", &[]).await?;
        }
        let df = ctx.sql(&sql).await?;
        let batches = df.collect().await?;
        if let Some(out) = out {
            let schema = batches.first().map(|b| b.schema()).unwrap_or_else(|| Arc::new(arrow::datatypes::Schema::empty()));
            let batches: Vec<_> = batches.into_iter().take_while(|_| true).collect();
            arrowio::write_ipc(std::path::Path::new(&out), &schema, &limit_rows(batches, limit))?;
            println!("{}", serde_json::json!({"out": out}));
        } else {
            let schema = batches.first().map(|b| b.schema()).unwrap_or_else(|| Arc::new(arrow::datatypes::Schema::empty()));
            let mut rows = Vec::new();
            'outer: for b in &batches {
                for r in 0..b.num_rows() {
                    let mut cells = Vec::with_capacity(b.num_columns());
                    for c in 0..b.num_columns() {
                        cells.push(arrowio::cell_json(b.column(c), r)?);
                    }
                    rows.push(cells);
                    if limit.map(|l| rows.len() >= l).unwrap_or(false) {
                        break 'outer;
                    }
                }
            }
            println!(
                "{}",
                serde_json::json!({
                    "columns": schema.fields().iter().map(|f| f.name().clone()).collect::<Vec<_>>(),
                    "rows": rows,
                })
            );
        }
        Ok(())
    })
}

fn limit_rows(batches: Vec<arrow::record_batch::RecordBatch>, limit: Option<usize>) -> Vec<arrow::record_batch::RecordBatch> {
    let Some(limit) = limit else { return batches };
    let mut left = limit;
    let mut out = Vec::new();
    for b in batches {
        if left == 0 {
            break;
        }
        let n = b.num_rows().min(left);
        out.push(b.slice(0, n));
        left -= n;
    }
    out
}

/// `session` builds a `SessionContext` fixed for determinism:
/// `target_partitions = 1`, batch size 8,192, time zone UTC.
pub fn session(target_partitions: usize, mem_mb: Option<u64>, _spill_mb: u64) -> R<SessionContext> {
    let mut cfg = SessionConfig::new()
        .with_target_partitions(target_partitions.max(1))
        .with_batch_size(8192);
    cfg.options_mut().execution.time_zone = "+00:00".parse().ok();
    if let Some(mb) = mem_mb {
        let rt = datafusion::execution::runtime_env::RuntimeEnvBuilder::new()
            .with_memory_pool(Arc::new(datafusion::execution::memory_pool::GreedyMemoryPool::new((mb * 1024 * 1024) as usize)))
            .build()?;
        return Ok(SessionContext::new_with_config_rt(cfg, Arc::new(rt)));
    }
    Ok(SessionContext::new_with_config(cfg))
}

/// Register a `NAME=URI` pair: a glob, a directory, or one file, under the
/// format the extension names. Globs are expanded to exact paths first —
/// `ListingTable` itself cannot see past the first `*`, so a spec glob
/// like `day=*/part-*.jsonl` would silently register zero files.
pub async fn register_uri(ctx: &SessionContext, name: &str, uris: &[String], format: &str, _partition_cols: &[String]) -> R<()> {
    use datafusion::datasource::listing::{ListingTable, ListingTableConfig, ListingTableUrl};
    let fmt = format_for(format, uris.first().map(String::as_str).unwrap_or(""))?;
    // The URI glob already selects the files; each file format's default
    // extension list (`.json` for ndjson, etc.) would silently drop valid
    // names like `*.jsonl`.
    let opts = ListingOptions::new(fmt).with_file_extension(String::new());
    let mut paths: Vec<ListingTableUrl> = Vec::new();
    for uri in uris {
        let path = crate::hash::uri_path(uri)?;
        if path.contains('*') || path.contains('?') {
            for p in crate::list::expand_glob(uri)? {
                paths.push(ListingTableUrl::parse(format!("file://{}", p.to_string_lossy())).map_err(|e| Fail::usage(format!("uri: {e}")))?);
            }
        } else {
            paths.push(ListingTableUrl::parse(&path).map_err(|e| Fail::usage(format!("uri {uri}: {e}")))?);
        }
    }
    if paths.is_empty() {
        return Err(Fail::query(format!("register {name}: no files match {}", uris.join(","))));
    }
    let config = ListingTableConfig::new_with_multi_paths(paths)
        .with_listing_options(opts)
        .infer_schema(&ctx.state())
        .await
        .map_err(|e| Fail::query(format!("register {name}: {e}")))?;
    let table = ListingTable::try_new(config).map_err(|e| Fail::query(format!("register {name}: {e}")))?;
    ctx.register_table(name, Arc::new(table))
        .map_err(|e| Fail::query(format!("register {name}: {e}")))?;
    Ok(())
}
