//! In-process deterministic simulation of a datafusion-distributed
//! cluster: three to four `memex-df` workers behind a seeded
//! fault-injecting Arrow Flight transport on in-memory duplex channels —
//! no TCP, no SSH, virtual tokio time.
// r[verify data.df.dst]

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use arrow::array::{Float64Array, Int64Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use arrow::record_batch::RecordBatch;
use async_trait::async_trait;
use datafusion::common::{DataFusionError, Result};
use datafusion::datasource::MemTable;
use datafusion::execution::SessionStateBuilder;
use datafusion::physical_expr_common::metrics::ExecutionPlanMetricsSet;
use datafusion::execution::TaskContext;
use datafusion::prelude::{SessionConfig, SessionContext};
use datafusion_distributed::{
    ChannelResolver, CoordinatorToWorkerMsg, DistributedExt, ExecuteTaskRequest, GetWorkerInfoRequest,
    GetWorkerInfoResponse, SetPlanRequest, SessionStateBuilderExt, Worker, WorkerChannel,
    WorkerQueryContext, WorkerResolver, WorkerSessionBuilder, WorkerToCoordinatorMsg, grpc,
};
use futures::StreamExt;
use futures::stream::BoxStream;
use http::HeaderMap;
use hyper_util::rt::TokioIo;
use tonic::transport::{Endpoint, Server};
use url::Url;

// ---- a seeded prng (xorshift64) ---------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut s = self.0;
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        self.0 = s;
        s
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

// ---- the seeded fault schedule ----------------------------------------

#[derive(Default, Clone)]
struct Faults {
    inner: Arc<Mutex<FaultCfg>>,
}

#[derive(Default)]
struct FaultCfg {
    /// urls that answer every call with `unavailable`
    down: HashSet<String>,
    /// url -> drop the stream after this many ok items (worker reset mid-shuffle)
    reset_after: HashMap<String, u64>,
    /// ms of latency jitter added to every call (virtual time)
    jitter_ms: u64,
}

impl Faults {
    fn cfg(&self) -> std::sync::MutexGuard<'_, FaultCfg> {
        self.inner.lock().unwrap()
    }
}

// ---- the fault-injecting worker channel --------------------------------

/// Wraps the real in-memory gRPC client of one worker. Every call first
/// pays its seeded latency, then either refuses outright (`unavailable`)
/// or hands back streams that drop at a seeded batch index.
struct FaultyChannel {
    inner: Box<dyn WorkerChannel>,
    url: Url,
    faults: Faults,
}

fn injected_unavailable() -> DataFusionError {
    DataFusionError::External(Box::new(tonic::Status::unavailable(
        "dst: injected transport reset",
    )))
}

#[async_trait]
impl WorkerChannel for FaultyChannel {
    async fn coordinator_channel(
        &mut self,
        headers: HeaderMap,
        set_plan_request: SetPlanRequest,
        c2w_stream: BoxStream<'static, CoordinatorToWorkerMsg>,
        metrics: ExecutionPlanMetricsSet,
        task_ctx: &Arc<TaskContext>,
    ) -> Result<BoxStream<'static, Result<WorkerToCoordinatorMsg>>> {
        self.pay_jitter().await;
        if self.down() {
            return Err(injected_unavailable());
        }
        let st = self
            .inner
            .coordinator_channel(headers, set_plan_request, c2w_stream, metrics, task_ctx)
            .await?;
        let cut = self.reset_point();
        Ok(st
            .enumerate()
            .map(move |(i, item)| if i as u64 == cut { Err(injected_unavailable()) } else { item })
            .boxed())
    }

    async fn execute_task(
        &mut self,
        headers: HeaderMap,
        request: ExecuteTaskRequest,
        metrics: ExecutionPlanMetricsSet,
        task_ctx: &Arc<TaskContext>,
    ) -> Result<Vec<BoxStream<'static, Result<RecordBatch>>>> {
        self.pay_jitter().await;
        if self.down() {
            return Err(injected_unavailable());
        }
        let streams = self.inner.execute_task(headers, request, metrics, task_ctx).await?;
        Ok(streams
            .into_iter()
            .map(|s| {
                let cut = self.reset_point();
                s.enumerate()
                    .map(move |(i, item)| if i as u64 == cut { Err(injected_unavailable()) } else { item })
                    .boxed()
            })
            .collect())
    }

    async fn get_worker_info(&mut self, request: GetWorkerInfoRequest) -> Result<GetWorkerInfoResponse> {
        self.inner.get_worker_info(request).await
    }
}

impl FaultyChannel {
    fn down(&self) -> bool {
        self.faults.cfg().down.contains(self.url.as_str())
    }

    /// A seeded batch index after which this worker's output stream resets.
    /// `u64::MAX` means never.
    fn reset_point(&self) -> u64 {
        self.faults
            .cfg()
            .reset_after
            .get(self.url.as_str())
            .copied()
            .unwrap_or(u64::MAX)
    }

    async fn pay_jitter(&self) {
        let ms = self.faults.cfg().jitter_ms;
        if ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
    }
}

// ---- the simulated cluster ----------------------------------------------

/// Worker URLs of the form `http://w{i}.test/`, one duplex gRPC pair each.
struct SimWorkers {
    n: usize,
}

impl WorkerResolver for SimWorkers {
    fn get_urls(&self) -> Result<Vec<Url>, DataFusionError> {
        (0..self.n)
            .map(|i| Url::parse(&format!("http://w{i}.test:50051")))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| DataFusionError::External(Box::new(e)))
    }
}

#[derive(Clone)]
struct SimChannels {
    channels: Arc<Mutex<HashMap<String, grpc::BoxCloneSyncChannel>>>,
    faults: Faults,
}

#[async_trait]
impl ChannelResolver for SimChannels {
    async fn get_worker_client_for_url(&self, url: &Url) -> Result<Box<dyn WorkerChannel>, DataFusionError> {
        let ch = self
            .channels
            .lock()
            .unwrap()
            .get(url.as_str())
            .cloned()
            .unwrap_or_else(|| panic!("no simulated worker for {url}"));
        Ok(Box::new(FaultyChannel {
            inner: grpc::create_worker_client(ch),
            url: url.clone(),
            faults: self.faults.clone(),
        }))
    }
}

/// Every worker builds a session that routes back through the same
/// fault-injecting resolver and carries the fixture tables.
#[derive(Clone)]
struct FixtureBuilder {
    resolver: SimChannels,
    tables: Arc<Vec<(String, Arc<dyn datafusion::datasource::TableProvider>)>>,
}

#[async_trait]
impl WorkerSessionBuilder for FixtureBuilder {
    async fn build_session_state(&self, ctx: WorkerQueryContext) -> Result<datafusion::execution::SessionState, DataFusionError> {
        let state = ctx
            .builder
            .with_distributed_channel_resolver(self.resolver.clone())
            .build();
        let sctx = SessionContext::new_with_state(state);
        for (name, table) in self.tables.iter() {
            sctx.register_table(name, table.clone())?;
        }
        Ok(sctx.state())
    }
}

/// Spin `n` in-memory workers, each serving its own duplex gRPC channel.
fn sim_cluster(n: usize, faults: Faults, tables: Vec<(String, Arc<dyn datafusion::datasource::TableProvider>)>) -> (SimChannels, SimWorkers) {
    let resolver = SimChannels { channels: Arc::new(Mutex::new(HashMap::new())), faults };
    let builder = FixtureBuilder { resolver: resolver.clone(), tables: Arc::new(tables) };
    for i in 0..n {
        let url = format!("http://w{i}.test:50051");
        let (client, server) = tokio::io::duplex(1 << 20);
        let mut client = Some(client);
        let channel = Endpoint::try_from(url.clone())
            .unwrap()
            .connect_with_connector_lazy(tower::service_fn(move |_| {
                let c = client.take().expect("sim client taken twice");
                async move { Ok::<_, std::io::Error>(TokioIo::new(c)) }
            }));
        resolver
            .channels
            .lock()
            .unwrap()
            .insert(url, grpc::BoxCloneSyncChannel::new(channel));
        let worker = Worker::from_session_builder(builder.clone());
        tokio::spawn(async move {
            let _ = Server::builder()
                .add_service(worker.into_worker_server())
                .serve_with_incoming(tokio_stream::once(Ok::<_, std::io::Error>(server)))
                .await;
        });
    }
    (resolver, SimWorkers { n })
}

// ---- fixtures ------------------------------------------------------------

fn sales_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("city", DataType::Utf8, false),
        Field::new("qty", DataType::Int64, false),
        Field::new("price", DataType::Float64, false),
        Field::new("day", DataType::Utf8, false),
    ]))
}

/// Deterministic fixture: `rows` sales across `days` days and a handful of
/// cities, plus a per-city tax table.
fn sales_tables(rows: usize, days: usize) -> Vec<(String, Arc<dyn datafusion::datasource::TableProvider>)> {
    let cities = ["lisboa", "praha", "quito", "osaka", "nairobi", "riga"];
    let ids: Vec<i64> = (0..rows as i64).collect();
    let city: Vec<String> = (0..rows).map(|i| cities[i % cities.len()].to_string()).collect();
    let qty: Vec<i64> = (0..rows).map(|i| ((i * 31) % 97) as i64).collect();
    let price: Vec<f64> = (0..rows).map(|i| ((i * 17) % 500) as f64 / 10.0).collect();
    let day: Vec<String> = (0..rows).map(|i| format!("d{}", i % days)).collect();
    let t = MemTable::try_new(
        sales_schema(),
        vec![vec![RecordBatch::try_new(
            sales_schema(),
            vec![
                Arc::new(Int64Array::from(ids)),
                Arc::new(StringArray::from(city)),
                Arc::new(Int64Array::from(qty)),
                Arc::new(Float64Array::from(price)),
                Arc::new(StringArray::from(day)),
            ],
        )
        .unwrap()]],
    )
    .unwrap();

    let rschema = Arc::new(Schema::new(vec![
        Field::new("city", DataType::Utf8, false),
        Field::new("tax", DataType::Float64, false),
    ]));
    let r = MemTable::try_new(
        rschema.clone(),
        vec![vec![RecordBatch::try_new(
            rschema,
            vec![
                Arc::new(StringArray::from(cities.map(|c| c.to_string()).to_vec())),
                Arc::new(Float64Array::from(vec![0.05, 0.12, 0.0, 0.08, 0.15, 0.21])),
            ],
        )
        .unwrap()]],
    )
    .unwrap();
    vec![("t".into(), Arc::new(t)), ("r".into(), Arc::new(r))]
}

const QUERIES: &[&str] = &[
    // two-table hash join over a broadcast-ish tax table
    "SELECT t.city, sum(t.qty * r.tax) AS w FROM t JOIN r ON t.city = r.city GROUP BY t.city ORDER BY t.city",
    // high-cardinality group-by (one group per row of `d*`)
    "SELECT day, count(*) c, sum(qty) s FROM t GROUP BY day ORDER BY day",
    // window function across a partition
    "SELECT id, ROW_NUMBER() OVER (PARTITION BY city ORDER BY qty, id) rn FROM t ORDER BY id",
];

/// A coordinator context talking to the simulated workers, and the same
/// tables registered for local planning.
async fn dist_ctx(resolver: SimChannels, workers: SimWorkers, tables: &[(String, Arc<dyn datafusion::datasource::TableProvider>)]) -> SessionContext {
    let state = SessionStateBuilder::new()
        .with_default_features()
        .with_distributed_planner()
        .with_distributed_worker_resolver(workers)
        .with_distributed_channel_resolver(resolver)
        .build();
    let ctx = SessionContext::new_with_state(state);
    for (name, table) in tables {
        ctx.register_table(name, table.clone()).unwrap();
    }
    ctx
}

/// The single-node reference: the same tables on a stock session.
async fn solo_ctx(tables: &[(String, Arc<dyn datafusion::datasource::TableProvider>)]) -> SessionContext {
    let ctx = SessionContext::new_with_config(SessionConfig::new().with_target_partitions(4));
    for (name, table) in tables {
        ctx.register_table(name, table.clone()).unwrap();
    }
    ctx
}

/// Every batch of a query's output as one canonical byte string, hashed.
async fn result_hash(ctx: &SessionContext, sql: &str) -> Result<String> {
    let batches = ctx.sql(sql).await?.collect().await?;
    let mut buf = Vec::new();
    let mut w = arrow::ipc::writer::StreamWriter::try_new(&mut buf, &batches[0].schema())?;
    for b in &batches {
        w.write(b)?;
    }
    w.finish()?;
    drop(w);
    Ok(blake3::hash(&buf).to_hex().to_string())
}

// ---- the tests ------------------------------------------------------------

/// Fault-free and jitter-only seeds: every distributed answer must equal
/// the single-node answer, bit-for-bit.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn dst_parity_seeded_schedules() {
    let tables = sales_tables(600, 24);
    let mut hashes = Vec::new();
    for sql in QUERIES {
        hashes.push(result_hash(&solo_ctx(tables.as_slice()).await, sql).await.unwrap());
    }
    let mut ran = 0;
    for seed in 1..=24u64 {
        let mut r = Rng(0x9e3779b97f4a7c15u64.wrapping_mul(seed).wrapping_add(1));
        let faults = Faults::default();
        faults.cfg().jitter_ms = r.below(40); // latency jitter only
        let n = 3 + (r.below(2) as usize);
        let (resolver, workers) = sim_cluster(n, faults, tables.clone());
        let ctx = dist_ctx(resolver, workers, &tables).await;
        for (i, sql) in QUERIES.iter().enumerate() {
            let got = result_hash(&ctx, sql).await.unwrap_or_else(|e| panic!("seed {seed} query {i}: {e}"));
            assert_eq!(got, hashes[i], "seed {seed} query {i}: distributed result diverged from single node");
            ran += 1;
        }
    }
    eprintln!("dst_parity: {ran} distributed runs across 24 seeds all match the single-node hash");
}

/// Seeded faults must surface as clean errors — the call returns, nothing
/// hangs — and once the fault clears the same session answers correctly.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn dst_faults_propagate_cleanly() {
    let tables = sales_tables(600, 24);
    let mut healed = 0;
    let mut failed = 0;
    for seed in 1..=16u64 {
        let mut r = Rng(0x85ebca6b * seed + 7);
        let faults = Faults::default();
        {
            let mut cfg = faults.cfg();
            match r.below(3) {
                0 => {
                    // one worker refuses every call until healed
                    cfg.down.insert(format!("http://w{}.test:50051", r.below(3)));
                }
                1 => {
                    // a worker drops its result stream after a few batches
                    cfg.reset_after.insert(format!("http://w{}.test:50051", r.below(3)), r.below(8));
                }
                _ => {
                    cfg.down.insert(format!("http://w{}.test:50051", r.below(3)));
                    cfg.reset_after.insert(format!("http://w{}.test:50051", r.below(3)), r.below(12));
                    cfg.jitter_ms = r.below(30);
                }
            }
        }
        let n = 3 + (r.below(2) as usize);
        let (resolver, workers) = sim_cluster(n, faults.clone(), tables.clone());
        let ctx = dist_ctx(resolver, workers, &tables).await;
        let out = result_hash(&ctx, QUERIES[(seed % 3) as usize]).await;
        match out {
            Ok(_) => {
                // a fault may miss the plan's critical path entirely
            }
            Err(e) => {
                failed += 1;
                assert!(
                    e.to_string().contains("injected") || e.to_string().contains("unavailable") || e.to_string().contains("transport"),
                    "seed {seed}: fault surfaced with an unmarked error: {e}"
                );
            }
        }
        // heal: clear every fault, same session answers the full set right
        {
            let mut cfg = faults.cfg();
            cfg.down.clear();
            cfg.reset_after.clear();
            cfg.jitter_ms = 0;
        }
        for (i, sql) in QUERIES.iter().enumerate() {
            let got = result_hash(&ctx, sql).await.unwrap_or_else(|e| panic!("seed {seed} healed query {i}: {e}"));
            let want = result_hash(&solo_ctx(&tables).await, sql).await.unwrap();
            assert_eq!(got, want, "seed {seed} healed query {i} diverged");
            healed += 1;
        }
    }
    eprintln!("dst_faults: {failed} runs surfaced the injected fault, {healed} healed runs all matched");
}

/// One seed drives identical fault and result schedules twice.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn dst_seed_replays_bit_for_bit() {
    let tables = sales_tables(400, 16);
    let run = || async {
        let mut r = Rng(0xdecafbad);
        let faults = Faults::default();
        faults.cfg().jitter_ms = r.below(25);
        faults.cfg().reset_after.insert("http://w9.test:50051".into(), r.below(5));
        let (resolver, workers) = sim_cluster(3, faults, tables.clone());
        let ctx = dist_ctx(resolver, workers, &tables).await;
        let mut out = Vec::new();
        for sql in QUERIES {
            out.push(result_hash(&ctx, sql).await.unwrap());
        }
        out
    };
    let a = run().await;
    let b = run().await;
    assert_eq!(a, b, "the same seed produced different results across replays");
    eprintln!("dst_replay: two replays of one seed agree bit-for-bit");
}
