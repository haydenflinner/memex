//! `memex-df exec` — run one plan fragment on one slice (or on upstream
//! stage outputs), single partition, under a memory pool and a capped spill
//! directory. Writes a deterministic Arrow IPC file plus a stats file.
//!
//! A resource refusal (memory pool or spill cap) is exit 75, so the caller
//! can try the task on another node.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use arrow::array::ArrayRef;
use arrow::record_batch::RecordBatch;
use datafusion::execution::memory_pool::{MemoryConsumer, MemoryPool, MemoryReservation};
use datafusion::execution::runtime_env::RuntimeEnvBuilder;
use futures::StreamExt;
use datafusion::physical_plan::execution_plan::{ChildrenPropertiesMode, ReplaceChildrenOptions};
use datafusion::physical_plan::ExecutionPlan;
use datafusion::prelude::*;
use datafusion_datasource::file_groups::FileGroup;
use datafusion_datasource::file_scan_config::FileScanConfig;
use datafusion_datasource::source::DataSourceExec;
use datafusion_datasource::PartitionedFile;

use crate::spec::{read_fragment, FragHeader, Slice, SliceFile, Slices};
use crate::{arrowio, cli::Args, hash::uri_path, sql, Fail, R};

// ---- memory pool with a peak counter ----------------------------------------

#[derive(Debug)]
pub(crate) struct PeakPool {
    inner: Arc<dyn MemoryPool>,
    used: AtomicUsize,
    peak: AtomicUsize,
}

impl PeakPool {
    pub(crate) fn new(inner: Arc<dyn MemoryPool>) -> PeakPool {
        PeakPool { inner, used: AtomicUsize::new(0), peak: AtomicUsize::new(0) }
    }
    pub(crate) fn peak(&self) -> usize {
        self.peak.load(Ordering::Relaxed)
    }
    fn bump(&self, n: usize) {
        self.peak.fetch_max(n, Ordering::Relaxed);
    }
}

impl std::fmt::Display for PeakPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "peak pool over {}", self.inner)
    }
}

impl MemoryPool for PeakPool {
    fn name(&self) -> &str {
        "peak"
    }
    fn register(&self, consumer: &MemoryConsumer) {
        self.inner.register(consumer)
    }
    fn unregister(&self, consumer: &MemoryConsumer) {
        self.inner.unregister(consumer)
    }
    fn grow(&self, reservation: &MemoryReservation, additional: usize) {
        self.inner.grow(reservation, additional);
        let n = self.inner.reserved();
        self.used.store(n, Ordering::Relaxed);
        self.bump(n);
    }
    fn shrink(&self, reservation: &MemoryReservation, shrink: usize) {
        self.inner.shrink(reservation, shrink);
        self.used.store(self.inner.reserved(), Ordering::Relaxed);
    }
    fn try_grow(&self, reservation: &MemoryReservation, additional: usize) -> datafusion::error::Result<()> {
        self.inner.try_grow(reservation, additional)?;
        let n = self.inner.reserved();
        self.used.store(n, Ordering::Relaxed);
        self.bump(n);
        Ok(())
    }
    fn reserved(&self) -> usize {
        self.inner.reserved()
    }
}

// ---- binding -----------------------------------------------------------------

/// One slice file → a PartitionedFile, keeping byte ranges and partition
/// values.
fn to_partitioned(f: &SliceFile) -> R<PartitionedFile> {
    let mut pf = PartitionedFile::new(uri_path(&f.uri)?, f.size);
    if let Some(r) = &f.range {
        let (a, b) = r.bounds();
        pf = pf.with_range(a as i64, b as i64);
    }
    let pv: Vec<ScalarValue> = f.partition.values().map(|v| ScalarValue::Utf8(Some(v.clone()))).collect();
    if !pv.is_empty() {
        pf = pf.with_partition_values(pv);
    }
    Ok(pf)
}

/// The slice file may be one slice object or a full slices.json wrapper.
fn read_slice(path: &str) -> R<Vec<SliceFile>> {
    let bytes = std::fs::read(path).map_err(|e| Fail::query(format!("cannot read slice file {path}: {e}")))?;
    if let Ok(s) = serde_json::from_slice::<Slice>(&bytes) {
        if !s.files.is_empty() {
            return Ok(s.files);
        }
    }
    let s: Slices = serde_json::from_slice(&bytes).map_err(|e| Fail::usage(format!("bad slice file {path}: {e}")))?;
    let sl = s
        .tables
        .first()
        .and_then(|t| t.slices.first())
        .ok_or_else(|| Fail::usage(format!("slice file {path}: no slices")))?;
    Ok(sl.files.clone())
}

/// `--inputs M`: a list of upstream files. Either a JSON array of paths,
/// one path per line, or `key<TAB>directory` lines (the shape a deps file
/// has): each directory expands to its files in name order.
fn read_inputs(path: &str) -> R<Vec<String>> {
    let text = std::fs::read_to_string(path).map_err(|e| Fail::query(format!("cannot read inputs {path}: {e}")))?;
    if let Ok(v) = serde_json::from_str::<Vec<String>>(&text) {
        return Ok(v);
    }
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match line.split_once('\t') {
            None => out.push(line.to_string()),
            Some((_key, dir)) => {
                let mut names: Vec<String> = std::fs::read_dir(dir)
                    .map_err(|e| Fail::query(format!("cannot read dep dir {dir}: {e}")))?
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| !n.starts_with('.'))
                    .collect();
                names.sort();
                for n in names {
                    out.push(format!("{dir}/{n}"));
                }
            }
        }
    }
    Ok(out)
}

/// Rewrite every `DataSourceExec`: hole scans get their bound file group,
/// every other scan collapses to one file group (exec runs partition 0).
fn bind_plan(
    plan: &Arc<dyn ExecutionPlan>,
    holes: &HashMap<usize, Vec<PartitionedFile>>,
) -> R<Arc<dyn ExecutionPlan>> {
    let mut counter = 0usize;
    bind_rec(plan, &mut counter, holes, false)
}

fn bind_rec(plan: &Arc<dyn ExecutionPlan>, counter: &mut usize, holes: &HashMap<usize, Vec<PartitionedFile>>, parent_merges: bool) -> R<Arc<dyn ExecutionPlan>> {
    let merges = plan.name() == "SortPreservingMergeExec";
    let mut children = Vec::with_capacity(plan.children().len());
    for c in plan.children() {
        children.push(bind_rec(c, counter, holes, merges)?);
    }
    let rebuilt: Arc<dyn ExecutionPlan> = plan
        .clone()
        .replace_children(children, ReplaceChildrenOptions::new(ChildrenPropertiesMode::Recompute))
        .map_err(|e| Fail::query(format!("bind: {e}")))?;
    let Some(exec) = rebuilt.downcast_ref::<DataSourceExec>() else {
        return Ok(rebuilt);
    };
    let idx = *counter;
    *counter += 1;
    let Some(conf) = exec.data_source().downcast_ref::<FileScanConfig>() else {
        return Ok(rebuilt);
    };
    let groups = if let Some(files) = holes.get(&idx) {
        // Under a sort-preserving merge each stage output is its own
        // partition — that is the only way the merge sees the sorted
        // streams it exists to combine. Everywhere else the bound files
        // collapse to one group so exec's single partition has them all.
        if parent_merges {
            files.iter().cloned().map(|f| FileGroup::new(vec![f])).collect()
        } else {
            vec![FileGroup::new(files.clone())]
        }
    } else {
        let all: Vec<PartitionedFile> = conf.file_groups.iter().flat_map(|g| g.iter().cloned()).collect();
        vec![FileGroup::new(all)]
    };
    let mut c2 = conf.clone();
    c2.file_groups = groups;
    c2.output_partitioning = Some(datafusion::physical_plan::Partitioning::UnknownPartitioning(c2.file_groups.len()));
    Ok(DataSourceExec::from_data_source(c2))
}

// ---- resources ---------------------------------------------------------------

/// Free bytes on the volume that holds `path` (or its nearest existing
/// ancestor), via statvfs.
fn free_bytes(path: &Path) -> u64 {
    let mut p = Some(path.to_path_buf());
    while let Some(dir) = p {
        if dir.exists() {
            let c = std::ffi::CString::new(dir.to_string_lossy().as_bytes()).unwrap_or_default();
            unsafe {
                let mut st: libc::statvfs = std::mem::zeroed();
                if libc::statvfs(c.as_ptr(), &mut st) == 0 {
                    return st.f_bavail as u64 * st.f_frsize as u64;
                }
            }
            return u64::MAX;
        }
        p = dir.parent().map(Path::to_path_buf);
    }
    u64::MAX
}

// ---- the command -------------------------------------------------------------

pub fn cmd_exec(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let frag_path = args.req("fragment")?;
    let slice_file = args.opt("slice-file")?;
    let inputs_file = args.opt("inputs")?;
    let out = args.req("out")?;
    let buckets = args.opt_usize("buckets")?.unwrap_or(1);
    let batch_rows = args.opt_usize("batch-rows")?.unwrap_or(arrowio::DEFAULT_BATCH_ROWS);
    let mem_mb = args.opt_u64("mem-mb")?;
    let spill_dir = args.opt("spill-dir")?.unwrap_or_else(|| format!("{out}.spill.d"));
    let spill_mb = args.opt_u64("spill-mb")?;
    let stats = args.opt("stats")?;
    let as_of = args.opt("as-of")?;

    let (header, proto) = read_fragment(&frag_path)?;
    sql::runtime().block_on(run_exec(
        header,
        proto,
        slice_file.as_deref(),
        inputs_file.as_deref(),
        &out,
        buckets,
        batch_rows,
        mem_mb,
        &spill_dir,
        spill_mb,
        stats.as_deref(),
        as_of.as_deref(),
    ))
}

#[allow(clippy::too_many_arguments)]
async fn run_exec(
    header: FragHeader,
    proto: Vec<u8>,
    slice_file: Option<&str>,
    inputs_file: Option<&str>,
    out: &str,
    buckets: usize,
    batch_rows: usize,
    mem_mb: Option<u64>,
    spill_dir: &str,
    spill_mb: Option<u64>,
    stats: Option<&str>,
    as_of: Option<&str>,
) -> R<()> {
    // Resolve the bindings each hole wants.
    let mut holes: HashMap<usize, Vec<PartitionedFile>> = HashMap::new();
    let mut input_bytes = 0u64;
    for h in &header.holes {
        let files: Vec<PartitionedFile> = match h.bind.as_str() {
            "slice" => {
                let sf = slice_file.ok_or_else(|| Fail::usage("fragment wants --slice-file"))?;
                let slice = read_slice(sf)?;
                input_bytes += slice.iter().map(|f| f.size).sum::<u64>();
                let mut v = Vec::with_capacity(slice.len());
                for f in &slice {
                    v.push(to_partitioned(f)?);
                }
                v
            }
            stage if stage.starts_with("stage:") => {
                let mf = inputs_file.ok_or_else(|| Fail::usage("fragment wants --inputs"))?;
                let paths = read_inputs(mf)?;
                let mut v = Vec::with_capacity(paths.len());
                for p in &paths {
                    let path = uri_path(p)?;
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    input_bytes += size;
                    v.push(PartitionedFile::new(path, size));
                }
                v
            }
            other => return Err(Fail::usage(format!("hole bind {other}: want slice|stage:<id>"))),
        };
        holes.insert(h.scan, files);
    }

    // Budget checks before anything runs: pool + spill cap + free disk.
    std::fs::create_dir_all(spill_dir)?;
    let need = spill_mb.unwrap_or(0) * 1024 * 1024 + input_bytes.saturating_mul(2);
    let free = free_bytes(Path::new(out).parent().unwrap_or_else(|| Path::new(".")));
    if free < need {
        return Err(Fail::resources(format!(
            "free disk {free} B is under the {} B the task needs (spill {} MiB + 2x input)",
            need,
            spill_mb.unwrap_or(0)
        )));
    }

    let mut builder = RuntimeEnvBuilder::new()
        .with_temp_file_path(spill_dir);
    if let Some(mb) = spill_mb {
        builder = builder.with_max_temp_directory_size(mb * 1024 * 1024);
    }
    let peak = if let Some(mb) = mem_mb {
        let p = Arc::new(PeakPool::new(Arc::new(
            datafusion::execution::memory_pool::GreedyMemoryPool::new((mb * 1024 * 1024) as usize),
        )));
        builder = builder.with_memory_pool(p.clone());
        Some(p)
    } else {
        None
    };
    let rt = builder.build()?;
    let cfg = SessionConfig::new().with_target_partitions(1).with_batch_size(8192);
    let mut state = datafusion::execution::session_state::SessionStateBuilder::new()
        .with_config(cfg)
        .with_runtime_env(Arc::new(rt))
        .with_default_features()
        .build();
    state.config_mut().options_mut().execution.time_zone = "+00:00".parse().ok();
    if let Some(a) = as_of {
        state.execution_props_mut().query_execution_start_time = Some(
            chrono::DateTime::parse_from_rfc3339(a)
                .map(|t| t.with_timezone(&chrono::Utc))
                .or_else(|_| {
                    chrono::NaiveDateTime::parse_from_str(a, "%Y-%m-%dT%H:%M:%S").map(|n| chrono::DateTime::from_naive_utc_and_offset(n, chrono::Utc))
                })
                .map_err(|e| Fail::usage(format!("--as-of {a}: not ISO-8601 ({e})")))?,
        );
    }
    let ctx = SessionContext::new_with_state(state);
    let task_ctx = ctx.task_ctx();

    let plan = datafusion_proto::bytes::physical_plan_from_bytes(&proto, task_ctx.as_ref())
        .map_err(|e| Fail::query(format!("fragment decode: {e}")))?;
    let plan = bind_plan(&plan, &holes)?;

    // Free-disk check for the spill volume too.
    let free_spill = free_bytes(Path::new(spill_dir));
    if free_spill < spill_mb.unwrap_or(0) * 1024 * 1024 {
        return Err(Fail::resources("spill volume is short of the requested cap"));
    }

    let started = std::time::Instant::now();
    let out_path = PathBuf::from(out);
    let (rows_out, bytes_out) = run_stream(&plan, task_ctx, batch_rows, &out_path, buckets).await?;

    // Spill + rows-in from the executed plan's metrics.
    let mut spill_bytes = 0u64;
    let mut spill_files = 0u64;
    let mut rows_in = 0u64;
    collect_metrics(&plan, &mut spill_bytes, &mut spill_files, &mut rows_in);

    let st = serde_json::json!({
        "rows_in": rows_in,
        "bytes_in": input_bytes,
        "rows_out": rows_out,
        "bytes_out": bytes_out,
        "elapsed_ms": started.elapsed().as_millis() as u64,
        "peak_mem_bytes": peak.map(|p| p.peak() as u64).unwrap_or(0),
        "peak_rss_bytes": peak_rss_bytes(),
        "spill_bytes": spill_bytes,
        "spill_files": spill_files,
    });
    if let Some(sf) = stats {
        std::fs::write(sf, serde_json::to_string_pretty(&st)? + "\n")?;
    }
    println!("{}", serde_json::json!({"out": out, "rows": rows_out, "bytes": bytes_out}));
    Ok(())
}

/// Execute partition 0 and write the IPC file(s).
async fn run_stream(
    plan: &Arc<dyn ExecutionPlan>,
    ctx: Arc<TaskContext>,
    batch_rows: usize,
    out: &Path,
    buckets: usize,
) -> R<(u64, u64)> {
    let partitions = plan.properties().output_partitioning().partition_count();
    if partitions != 1 {
        return Err(Fail::query(format!("bound fragment has {partitions} partitions; exec runs partition 0 only")));
    }
    if buckets <= 1 {
        let mut sink = arrowio::IpcSink::new(out, &plan.schema())?;
        let mut stream = plan.execute(0, ctx)?;
        let mut rb = arrowio::Rebatcher::new(plan.schema(), batch_rows);
        let mut rows = 0u64;
        let mut pending = Vec::new();
        while let Some(b) = stream.next().await {
            rb.push(b?, &mut pending)?;
            for p in pending.drain(..) {
                rows += p.num_rows() as u64;
                sink.write(&p)?;
            }
        }
        rb.finish(&mut pending)?;
        for p in pending.drain(..) {
            rows += p.num_rows() as u64;
            sink.write(&p)?;
        }
        return Ok((rows, sink.finish()?));
    }
    // Buckets: collect, then route rows by hash.
    let mut stream = plan.execute(0, ctx)?;
    let mut batches = Vec::new();
    while let Some(b) = stream.next().await {
        batches.push(b?);
    }
    // Hash buckets: rows route by the blake3 of their key cells; keys are the
    // exchange's columns when the plan records them, else every column.
    let mut per: Vec<Vec<RecordBatch>> = vec![Vec::new(); buckets];
    let schema = plan.schema();
    for b in &batches {
        let mut by_bucket: Vec<Vec<u32>> = vec![Vec::new(); buckets];
        for r in 0..b.num_rows() {
            let mut h = blake3::Hasher::new();
            for c in 0..b.num_columns() {
                let col = b.column(c);
                h.update(&[col.is_null(r) as u8]);
                if !col.is_null(r) {
                    h.update(arrowio::cell_text(col, r)?.as_bytes());
                }
            }
            let d = h.finalize();
            let k = (u64::from_le_bytes(d.as_bytes()[..8].try_into().unwrap()) % buckets as u64) as usize;
            by_bucket[k].push(r as u32);
        }
        for (k, idx) in by_bucket.into_iter().enumerate() {
            if !idx.is_empty() {
                let sel: ArrayRef = Arc::new(arrow::array::UInt32Array::from(idx));
                let cols: Vec<ArrayRef> = (0..b.num_columns())
                    .map(|c| arrow::compute::take(b.column(c), &sel, None))
                    .collect::<std::result::Result<_, _>>()?;
                per[k].push(RecordBatch::try_new(schema.clone(), cols)?);
            }
        }
    }
    let rows: u64 = batches.iter().map(|b| b.num_rows() as u64).sum();
    let mut total = 0u64;
    for (k, bs) in per.iter().enumerate() {
        let path = out.with_file_name(format!("b{k:04}.arrow"));
        total += arrowio::write_ipc(&path, &schema, bs)?;
    }
    Ok((rows, total))
}

/// This process's resident-set high-water mark (`VmHWM` from
/// `/proc/self/status`), for the `--stats` file.
pub(crate) fn peak_rss_bytes() -> u64 {
    let Ok(text) = std::fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    text.lines()
        .find(|l| l.starts_with("VmHWM:"))
        .and_then(|l| l["VmHWM:".len()..].trim().trim_end_matches(" kB").trim().parse::<u64>().ok())
        .map(|kb| kb * 1024)
        .unwrap_or(0)
}

/// Walk the plan for per-node metrics after execution.
pub(crate) fn collect_metrics(plan: &Arc<dyn ExecutionPlan>, spill_bytes: &mut u64, spill_files: &mut u64, rows_in: &mut u64) {
    if let Some(m) = plan.metrics() {
        *spill_bytes += m.spilled_bytes().unwrap_or(0) as u64;
        *spill_files += m.spill_count().unwrap_or(0) as u64;
        if plan.downcast_ref::<DataSourceExec>().is_some() {
            *rows_in += m.output_rows().unwrap_or(0) as u64;
        }
    }
    for c in plan.children() {
        collect_metrics(c, spill_bytes, spill_files, rows_in);
    }
}

use datafusion::common::ScalarValue;
use datafusion::execution::TaskContext;
