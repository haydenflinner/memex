//! `memex-df worker` — a datafusion-distributed worker serving Arrow
//! Flight over gRPC, and `memex-df distributed` — a coordinator that
//! plans one query across live workers, so multi-stage joins and
//! high-cardinality group-bys shuffle RecordBatches in memory and no
//! intermediate shuffle file is ever written.
//!
//! Both commands keep the contract of the other modes: one JSON object
//! on stdout, logs on stderr, a memory pool and a capped spill dir, and
//! the same volatility / `as_of` rules a `plan` applies.

use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use arrow::record_batch::RecordBatch;
use datafusion::common::extensions_options;
use datafusion::common::ScalarValue;
use datafusion::config::ConfigExtension;
use datafusion::execution::memory_pool::GreedyMemoryPool;
use datafusion::execution::runtime_env::RuntimeEnvBuilder;
use datafusion::execution::{SessionState, SessionStateBuilder};
use datafusion::prelude::*;
use datafusion_distributed::{
    DistributedExt, SessionStateBuilderExt, Worker, WorkerQueryContext, WorkerResolver,
    WorkerSessionBuilder,
};
use datafusion_datasource::file_groups::FileGroup;
use url::Url;

use crate::exec::{collect_metrics, peak_rss_bytes, PeakPool};
use crate::spec::{Slices, Spec};
use crate::{arrowio, cli::Args, hash::uri_path, plan, spec, sql, Fail, R};

pub const DATAFUSION_DISTRIBUTED_VERSION: &str = "6.0.0";

// ---- the query clock --------------------------------------------------

extensions_options! {
    /// The coordinator's pinned `as_of` start time, carried to workers in
    /// gRPC metadata so `now()` and `current_date` evaluate to the same
    /// instant everywhere a stage of the query runs.
    pub struct MemexClock {
        /// nanoseconds since the epoch the query's clock is pinned to; 0 means unset
        pub start_time_ns: u64, default = 0
    }
}

impl ConfigExtension for MemexClock {
    const PREFIX: &'static str = "memex";
}

/// The worker-side session builder: every task session gets the config
/// the coordinator sent — including `MemexClock`, so `now()` reads the
/// query's pinned instant, not the worker's wall clock.
#[derive(Debug, Clone)]
struct MemexWorkerSession;

#[async_trait::async_trait]
impl WorkerSessionBuilder for MemexWorkerSession {
    async fn build_session_state(
        &self,
        ctx: WorkerQueryContext,
    ) -> Result<SessionState, datafusion::common::DataFusionError> {
        let mut st = ctx
            .builder
            .with_distributed_option_extension_from_headers::<MemexClock>(&ctx.headers)?
            .build();
        if let Some(c) = st.config().options().extensions.get::<MemexClock>() {
            if c.start_time_ns > 0 {
                st.execution_props_mut().query_execution_start_time =
                    Some(chrono::DateTime::from_timestamp_nanos(c.start_time_ns as i64));
            }
        }
        Ok(st)
    }
}

// ---- busy tracking for --idle-secs -------------------------------------

#[derive(Clone)]
struct Busy {
    inflight: Arc<AtomicUsize>,
    last_done: Arc<Mutex<Instant>>,
}

#[derive(Clone)]
struct BusySvc<S> {
    inner: S,
    busy: Busy,
}

impl<S, Req> tower::Service<Req> for BusySvc<S>
where
    S: tower::Service<Req> + Clone + Send + 'static,
    S::Future: Send + 'static,
    S::Response: Send + 'static,
    S::Error: Send + 'static,
    Req: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn std::future::Future<Output = Result<S::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Req) -> Self::Future {
        self.busy.inflight.fetch_add(1, Ordering::Relaxed);
        let busy = self.busy.clone();
        // The clone dance a tower service needs before it can be called.
        let mut inner = self.inner.clone();
        std::mem::swap(&mut self.inner, &mut inner);
        Box::pin(async move {
            let r = inner.call(req).await;
            busy.inflight.fetch_sub(1, Ordering::Relaxed);
            if let Ok(mut t) = busy.last_done.lock() {
                *t = Instant::now();
            }
            r
        })
    }
}

// ---- worker ------------------------------------------------------------

/// A runtime env under the worker's own memory pool and spill caps.
fn worker_runtime_env(mem_mb: Option<u64>, spill_dir: Option<&str>, spill_mb: Option<u64>) -> R<datafusion::execution::runtime_env::RuntimeEnv> {
    let mut b = RuntimeEnvBuilder::new();
    if let Some(d) = spill_dir {
        std::fs::create_dir_all(d)?;
        b = b.with_temp_file_path(d);
    }
    if let Some(mb) = spill_mb {
        b = b.with_max_temp_directory_size(mb * 1024 * 1024);
    }
    if let Some(mb) = mem_mb {
        b = b.with_memory_pool(Arc::new(GreedyMemoryPool::new((mb * 1024 * 1024) as usize)));
    }
    Ok(b.build()?)
}

pub fn cmd_worker(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let bind = args.req("bind")?;
    let mem_mb = args.opt_u64("mem-mb")?;
    let spill = args.opt("spill")?.or(args.opt("spill-dir")?);
    let spill_mb = args.opt_u64("spill-mb")?;
    let idle_secs = args.opt_u64("idle-secs")?.unwrap_or(0);
    let threads = args.opt_usize("threads")?.unwrap_or(4);
    let ready = args.opt("ready")?;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads.max(1))
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(run_worker(&bind, mem_mb, spill.as_deref(), spill_mb, idle_secs, ready.as_deref()))
}

async fn run_worker(
    bind: &str,
    mem_mb: Option<u64>,
    spill: Option<&str>,
    spill_mb: Option<u64>,
    idle_secs: u64,
    ready: Option<&str>,
) -> R<()> {
    let env = worker_runtime_env(mem_mb, spill, spill_mb)?;
    let worker = Worker::from_session_builder(MemexWorkerSession)
        .with_runtime_env(Arc::new(env))
        .with_version(format!("memex-df {} df-dist {}", crate::cli::MEMEX_DF_VERSION, DATAFUSION_DISTRIBUTED_VERSION));

    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| Fail::query(format!("worker bind {bind}: {e}")))?;
    let local: SocketAddr = listener.local_addr().map_err(|e| Fail::query(format!("worker bind {bind}: {e}")))?;
    let line = serde_json::json!({
        "listening": local.to_string(),
        "version": crate::cli::MEMEX_DF_VERSION,
        "datafusion_distributed": DATAFUSION_DISTRIBUTED_VERSION,
    })
    .to_string();
    println!("{line}");
    if let Some(p) = ready {
        std::fs::write(p, line + "\n")?;
    }

    let busy = Busy { inflight: Arc::new(AtomicUsize::new(0)), last_done: Arc::new(Mutex::new(Instant::now())) };
    let busy2 = busy.clone();
    let shutdown = async move {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler");
        let mut intr = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
            .expect("SIGINT handler");
        let idle = async move {
            if idle_secs == 0 {
                std::future::pending::<()>().await;
            }
            let started = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let quiet_for = match busy2.last_done.lock() {
                    Ok(t) => t.elapsed(),
                    Err(_) => Duration::ZERO,
                };
                if busy2.inflight.load(Ordering::Relaxed) == 0
                    && quiet_for.min(started.elapsed()) >= Duration::from_secs(idle_secs)
                {
                    break;
                }
            }
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = intr.recv() => {}
            _ = idle => {}
        }
    };

    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
    tonic::transport::Server::builder()
        .layer(tower::layer::layer_fn(move |s| BusySvc { inner: s, busy: busy.clone() }))
        .add_service(worker.into_worker_server())
        .serve_with_incoming_shutdown(incoming, shutdown)
        .await
        .map_err(|e| Fail::query(format!("worker serve: {e}")))?;
    Ok(())
}

// ---- the worker roster --------------------------------------------------

/// The coordinator's view of the cluster: the URLs the DICE node roster
/// handed us on `--workers`. Discovery is the caller's; this is a pure
/// lookup, the shape `WorkerResolver` wants.
struct Roster {
    urls: Vec<Url>,
}

impl WorkerResolver for Roster {
    fn get_urls(&self) -> Result<Vec<Url>, datafusion::common::DataFusionError> {
        Ok(self.urls.clone())
    }
}

fn parse_workers(list: &str) -> R<Vec<Url>> {
    let mut out = Vec::new();
    for u in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let u = if u.contains("://") { u.to_string() } else { format!("http://{u}") };
        out.push(Url::parse(&u).map_err(|e| Fail::usage(format!("worker url {u}: {e}")))?);
    }
    if out.is_empty() {
        return Err(Fail::usage("--workers names no worker urls"));
    }
    Ok(out)
}

// ---- table registration -------------------------------------------------

/// Partition values pulled out of `name=value` path segments, for files
/// that arrive with no slice document.
fn hive_partition_values(path: &str, cols: &[plan::FieldPair]) -> Vec<(String, Option<String>)> {
    cols.iter()
        .map(|(n, _)| {
            let seg = path
                .split('/')
                .find_map(|s| s.split_once('=').filter(|(k, _)| *k == n.as_str()).map(|(_, v)| v.to_string()));
            (n.clone(), seg)
        })
        .collect()
}

/// Register one spec table: the kept slices document when there is one,
/// else the spec's uris with every file its own file group.
async fn register_spec_table(
    ctx: &SessionContext,
    t: &spec::SpecTable,
    slices: Option<&Slices>,
) -> R<()> {
    let schema = plan::schema_of(t)?;
    let pcols: Vec<plan::FieldPair> = t
        .partition_cols
        .iter()
        .filter(|n| schema.field_with_name(n).is_err())
        .map(|n| (n.clone(), ScalarValue::Utf8(None)))
        .collect();
    let mut groups: Vec<FileGroup> = Vec::new();
    match slices.and_then(|s| s.table(&t.name)) {
        Some(st) => {
            for s in &st.slices {
                groups.push(plan::group_of(s, pcols.as_slice())?);
            }
        }
        None => {
            for uri in &t.uris {
                let path = uri_path(uri)?;
                let files = if path.contains('*') || path.contains('?') {
                    crate::list::expand_glob(uri)?
                } else {
                    vec![std::path::PathBuf::from(&path)]
                };
                for f in files {
                    let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
                    let mut pf = datafusion_datasource::PartitionedFile::new(f.to_string_lossy().into_owned(), size);
                    let pv: Vec<ScalarValue> = hive_partition_values(&f.to_string_lossy(), &pcols)
                        .into_iter()
                        .map(|(_, v)| ScalarValue::Utf8(v))
                        .collect();
                    if !pv.is_empty() {
                        pf = pf.with_partition_values(pv);
                    }
                    groups.push(FileGroup::new(vec![pf]));
                }
            }
        }
    }
    if groups.is_empty() {
        return Err(Fail::query(format!("register {}: no files match {}", t.name, t.uris.join(","))));
    }
    let provider = plan::SlicedTable {
        schema,
        format: sql::format_for(&t.format, t.uris.first().map(String::as_str).unwrap_or(""))?,
        groups,
        partition_cols: pcols,
    };
    ctx.register_table(&t.name, Arc::new(provider))
        .map_err(|e| Fail::query(format!("register {}: {e}", t.name)))?;
    Ok(())
}

// ---- the coordinator command ---------------------------------------------

pub fn cmd_distributed(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let workers = args.req("workers")?;
    let sql_text = args.opt("sql")?;
    let spec_path = args.opt("spec")?;
    let slices_path = args.opt("slices")?;
    let out = args.opt("out")?;
    let stats = args.opt("stats")?;
    let batch_rows = args.opt_usize("batch-rows")?.unwrap_or(arrowio::DEFAULT_BATCH_ROWS);
    let mem_mb = args.opt_u64("mem-mb")?;
    let spill = args.opt("spill")?.or(args.opt("spill-dir")?);
    let spill_mb = args.opt_u64("spill-mb")?;
    let as_of = args.opt("as-of")?;
    let allow_volatile = args.has("allow-volatile");
    let tp = args.opt_usize("target-partitions")?.or(args.opt_usize("threads")?).unwrap_or(4);
    let limit = args.opt_usize("limit")?;
    let explain = args.has("explain");

    sql::runtime().block_on(run_distributed(
        &workers,
        sql_text.as_deref(),
        spec_path.as_deref(),
        slices_path.as_deref(),
        &args,
        out.as_deref(),
        stats.as_deref(),
        batch_rows,
        mem_mb,
        spill.as_deref(),
        spill_mb,
        as_of.as_deref(),
        allow_volatile,
        tp,
        limit,
        explain,
    ))
}

#[allow(clippy::too_many_arguments)]
async fn run_distributed(
    workers: &str,
    sql_text: Option<&str>,
    spec_path: Option<&str>,
    slices_path: Option<&str>,
    args: &Args,
    out: Option<&str>,
    stats: Option<&str>,
    batch_rows: usize,
    mem_mb: Option<u64>,
    spill: Option<&str>,
    spill_mb: Option<u64>,
    as_of: Option<&str>,
    allow_volatile: bool,
    tp: usize,
    limit: Option<usize>,
    explain: bool,
) -> R<()> {
    let urls = parse_workers(workers)?;

    // One query text: the spec's bound SQL, or --sql directly.
    let mut spec: Option<Spec> = None;
    let text = match (spec_path, sql_text) {
        (Some(p), _) => {
            let (s, _b) = Spec::read(p)?;
            let t = s.bound_sql()?;
            spec = Some(s);
            t
        }
        (None, Some(s)) => s.to_string(),
        (None, None) => return Err(Fail::usage("distributed wants --spec FILE or --sql TEXT")),
    };
    let slices = match slices_path {
        Some(p) => Some(Slices::read(p)?),
        None => None,
    };
    let as_of: Option<String> = as_of.map(String::from).or_else(|| spec.as_ref().map(|s| s.as_of.clone()));
    let as_of = if as_of.as_deref().unwrap_or("").is_empty() { None } else { as_of };
    let allow = allow_volatile
        || spec
            .as_ref()
            .map(|s| s.opts.get("allow_volatile").map(String::as_str) == Some("true"))
            .unwrap_or(false);
    let as_of_t = match as_of.as_deref() {
        Some(a) => Some(plan::chrono_free_parse(a).map_err(|e| Fail::usage(format!("--as-of {a}: {e}")))?),
        None => None,
    };

    // Coordinator session: deterministic clock and timezone, the worker
    // roster, and the distributed planner over the default one.
    let mut cfg = SessionConfig::new().with_target_partitions(tp.max(1)).with_batch_size(8192);
    cfg.options_mut().execution.time_zone = "+00:00".parse().ok();

    let mut rtb = RuntimeEnvBuilder::new();
    if let Some(d) = spill {
        std::fs::create_dir_all(d)?;
        rtb = rtb.with_temp_file_path(d);
    }
    if let Some(mb) = spill_mb {
        rtb = rtb.with_max_temp_directory_size(mb * 1024 * 1024);
    }
    let peak = if let Some(mb) = mem_mb {
        let p = Arc::new(PeakPool::new(Arc::new(GreedyMemoryPool::new((mb * 1024 * 1024) as usize))));
        rtb = rtb.with_memory_pool(p.clone());
        Some(p)
    } else {
        None
    };
    let rt = rtb.build()?;

    let mut sb = SessionStateBuilder::new()
        .with_default_features()
        .with_config(cfg)
        .with_runtime_env(Arc::new(rt))
        .with_distributed_worker_resolver(Roster { urls: urls.clone() })
        .with_distributed_planner()
        .with_distributed_metrics_collection(true)
        .map_err(|e| Fail::query(format!("distributed config: {e}")))?;
    if let Some(t) = as_of_t {
        sb = sb.with_distributed_option_extension(MemexClock { start_time_ns: t.timestamp_nanos_opt().unwrap_or(0).max(0) as u64 });
    }
    let state = sb.build();
    let ctx = SessionContext::new_with_state(state);

    // Tables: spec tables via slices or globs, then plain --table NAME=URI.
    if let Some(s) = &spec {
        for t in &s.tables {
            register_spec_table(&ctx, t, slices.as_ref()).await?;
        }
    }
    for t in args.opts.get("table").cloned().unwrap_or_default() {
        let tv = t.to_str().ok_or_else(|| Fail::usage("--table is not utf-8"))?;
        let (name, uri) = tv.split_once('=').ok_or_else(|| Fail::usage(format!("--table wants NAME=URI, got {tv}")))?;
        sql::register_uri(&ctx, name, &[uri.to_string()], "", &[]).await?;
    }

    // Plan on a state clone: SessionContext::state() restamps the query
    // start time with the wall clock, which would erase `as_of`.
    let mut state = ctx.state();
    if let Some(t) = as_of_t {
        state.execution_props_mut().query_execution_start_time = Some(t);
    }
    let logical = state.create_logical_plan(&text).await?;
    let (volatile, clocky) = plan::scan_functions(&logical);
    if clocky && as_of_t.is_none() {
        return Err(Fail::query("the query reads the clock (now()/current_date); pass --as-of or set as_of in the spec so the value is part of the query hash"));
    }
    if volatile && !allow {
        return Err(Fail::query("the query is volatile (random() and friends); pass --allow-volatile or set allow_volatile in the spec to run it uncached"));
    }
    let plan = state.create_physical_plan(&logical).await?;
    if explain {
        eprintln!("{}", datafusion::physical_plan::displayable(plan.as_ref()).indent(true));
        eprintln!("{}", datafusion_distributed::display_plan_ascii(plan.as_ref(), false));
    }
    let task_ctx = state.task_ctx();

    let started = Instant::now();
    let spill_dir = spill.map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(".spill-distributed"));
    let spill_files_before = count_files(&spill_dir);

    // Collect through the distributed plan: RecordBatches stream up from
    // the workers over Arrow Flight; nothing lands on disk in between.
    let batches: Vec<RecordBatch> = sql::collect_plan(plan.clone(), task_ctx).await?;
    let elapsed = started.elapsed();
    let flight_batches = batches.len() as u64;
    // A shuffle hands batches up in task-completion order; sort the rows
    // once so identical inputs always write an identical `result.arrow`
    // — its content hash is what the cluster core caches and cuts off on.
    let batches = canonical_order(&plan.schema(), batches);

    // The wire truth: each task's channel counted the Arrow bytes it
    // streamed to the coordinator (shuffles and the final result). Fall
    // back to the result's own size when no metrics collection ran.
    let mut wire_bytes = 0u64;
    if let Some(de) = plan.as_ref().downcast_ref::<datafusion_distributed::DistributedExec>() {
        if let Some(tasks) = de.wait_for_metrics().await {
            for tm in tasks.values() {
                for set in tm.pre_order_plan_metrics.iter().chain(std::iter::once(&tm.task_metrics)) {
                    wire_bytes += metric_sum(set, "bytes_transferred");
                }
            }
        }
    }
    let result_bytes: u64 = batches.iter().map(|b| b.get_array_memory_size() as u64).sum();
    let flight_bytes = if wire_bytes > 0 { wire_bytes } else { result_bytes };
    let rows: u64 = batches.iter().map(|b| b.num_rows() as u64).sum();
    let schema = plan.schema();

    let Some(o) = out else {
        let mut out_rows = Vec::new();
        'outer: for b in &batches {
            for r in 0..b.num_rows() {
                let mut cells = Vec::with_capacity(b.num_columns());
                for c in 0..b.num_columns() {
                    cells.push(arrowio::cell_json(b.column(c), r)?);
                }
                out_rows.push(cells);
                if limit.map(|l| out_rows.len() >= l).unwrap_or(false) {
                    break 'outer;
                }
            }
        }
        println!(
            "{}",
            serde_json::json!({
                "columns": schema.fields().iter().map(|f| f.name().clone()).collect::<Vec<_>>(),
                "rows": out_rows,
            })
        );
        return Ok(());
    };

    let out_path = std::path::Path::new(o);
    let mut sink = arrowio::IpcSink::new(out_path, &schema)?;
    let mut rb = arrowio::Rebatcher::new(schema.clone(), batch_rows);
    let mut pending = Vec::new();
    for b in &batches {
        rb.push(b.clone(), &mut pending)?;
        for p in pending.drain(..) {
            sink.write(&p)?;
        }
    }
    rb.finish(&mut pending)?;
    for p in pending.drain(..) {
        sink.write(&p)?;
    }
    let bytes_out = sink.finish()?;
    let blake3 = spec::hex(blake3::hash(&std::fs::read(out_path)?).as_bytes());

    let shuffle_files = count_files(&spill_dir).saturating_sub(spill_files_before);
    let mut spill_bytes = 0u64;
    let mut spill_files = 0u64;
    let mut rows_in = 0u64;
    collect_metrics(&plan, &mut spill_bytes, &mut spill_files, &mut rows_in);

    let st = serde_json::json!({
        "workers_used": urls.len(),
        "flight_batches_received": flight_batches,
        "flight_bytes_transferred": flight_bytes,
        "shuffle_files_written": shuffle_files,
        "spill_bytes": spill_bytes,
        "spill_files": spill_files,
        "rows_in": rows_in,
        "rows_out": rows,
        "bytes_out": bytes_out,
        "result_blake3": blake3,
        "elapsed_ms": elapsed.as_millis() as u64,
        "peak_mem_bytes": peak.map(|p| p.peak() as u64).unwrap_or(0),
        "peak_rss_bytes": peak_rss_bytes(),
    });
    if let Some(sf) = stats {
        std::fs::write(sf, serde_json::to_string_pretty(&st)? + "\n")?;
    }
    println!("{}", serde_json::json!({"out": out.unwrap(), "rows": rows, "bytes": bytes_out, "blake3": blake3}));
    Ok(())
}

/// One stable row order for the collected batches: a lexicographic sort
/// over every column. A column type `lexsort` cannot compare (a nested
/// list, say) falls back to the natural order.
fn canonical_order(schema: &arrow::datatypes::SchemaRef, batches: Vec<RecordBatch>) -> Vec<RecordBatch> {
    if batches.iter().map(|b| b.num_rows()).sum::<usize>() <= 1 {
        return batches;
    }
    let concat = match arrow::compute::concat_batches(schema, batches.iter()) {
        Ok(c) => c,
        Err(_) => return batches,
    };
    let cols: Vec<arrow::compute::SortColumn> = concat
        .columns()
        .iter()
        .map(|c| arrow::compute::SortColumn { values: c.clone(), options: None })
        .collect();
    match arrow::compute::lexsort_to_indices(&cols, None)
        .and_then(|idx| arrow::compute::take_record_batch(&concat, &idx))
    {
        Ok(sorted) => vec![sorted],
        Err(_) => batches,
    }
}

/// Sum one named metric across a set (each task contributes one entry
/// per partition, so iteration adds them all).
fn metric_sum(set: &datafusion::physical_plan::metrics::MetricsSet, name: &str) -> u64 {
    set.iter()
        .filter(|m| m.value().name() == name)
        .map(|m| m.value().as_usize() as u64)
        .sum()
}

fn count_files(dir: &std::path::Path) -> u64 {
    let mut n = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                match e.file_type() {
                    Ok(t) if t.is_dir() => stack.push(e.path()),
                    Ok(t) if t.is_file() => n += 1,
                    _ => {}
                }
            }
        }
    }
    n
}
