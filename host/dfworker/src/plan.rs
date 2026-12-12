//! `memex-df plan --spec S --slices L --out DIR` — builds the physical
//! plan for a spec, cuts it at the first exchange above the driving scan,
//! and writes `plan.json` plus one `frag-<stage>.bin` per stage.
//!
//! A map fragment is serialized with the driving scan's file groups empty;
//! the worker fills one slice at run time. That is what keeps the fragment
//! hash stable when a shard is added.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use arrow::datatypes::{DataType, FieldRef, Schema, SchemaRef};
use datafusion::common::tree_node::TreeNode;
use datafusion::common::DFSchema;
use datafusion::datasource::file_format::FileFormat;
use datafusion::execution::object_store::ObjectStoreUrl;
use datafusion::logical_expr::{Expr, TableProviderFilterPushDown, TableType};
use datafusion::physical_plan::ExecutionPlan;

use datafusion_datasource::file_groups::FileGroup;
use datafusion_datasource::file_scan_config::{FileScanConfig, FileScanConfigBuilder};
use datafusion_datasource::source::DataSourceExec;
use datafusion_datasource::{PartitionedFile, TableSchema};
use datafusion_expr::expr::ScalarFunction;
use datafusion_expr::physical_planning_context::PhysicalPlanningContext;

use crate::hash::uri_path;
use crate::spec::{hex, FragHeader, Hole, Slice, SliceFile, Slices, Spec};
use crate::{cli::Args, cli::ABI, sql, Fail, R};

const WHOLE_BELOW: u64 = 256 * 1024 * 1024;

/// Scalar functions whose value comes from the query start time: they are
/// stable, not volatile, so the volatility walk does not catch them. A plan
/// that names one needs `as_of` to stay deterministic.
const TIME_FUNCS: &[&str] = &["now", "current_date", "current_time", "today", "localtimestamp"];

// ---- the sliced driving table --------------------------------------------

/// A table provider that puts one slice's files in each file group, so the
/// scan has exactly `slices.len()` partitions.
pub(crate) struct SlicedTable {
    pub(crate) schema: SchemaRef,
    pub(crate) format: Arc<dyn FileFormat>,
    pub(crate) groups: Vec<FileGroup>,
    pub(crate) partition_cols: Vec<FieldPair>,
}

pub(crate) type FieldPair = (String, ScalarValue);

impl std::fmt::Debug for SlicedTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SlicedTable").finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl datafusion::catalog::TableProvider for SlicedTable {
    fn schema(&self) -> SchemaRef {
        self.schema.clone()
    }
    fn table_type(&self) -> TableType {
        TableType::Base
    }
    fn supports_filters_pushdown(&self, filters: &[&Expr]) -> datafusion::error::Result<Vec<TableProviderFilterPushDown>> {
        // Filters stay above the scan as FilterExec; partition pruning below
        // reads them there.
        Ok(vec![TableProviderFilterPushDown::Unsupported; filters.len()])
    }
    async fn scan(
        &self,
        _state: &dyn datafusion::catalog::Session,
        projection: Option<&[usize]>,
        _filters: &[Expr],
        _limit: Option<usize>,
    ) -> datafusion::error::Result<Arc<dyn ExecutionPlan>> {
        let pcols: Vec<Arc<Field>> = self
            .partition_cols
            .iter()
            .map(|(n, _)| Arc::new(Field::new(n.as_str(), DataType::Utf8, true)))
            .collect();
        let source = self.format.file_source(TableSchema::builder(self.schema.clone()).with_table_partition_cols(pcols).build());
        let conf = FileScanConfigBuilder::new(ObjectStoreUrl::local_filesystem(), source)
            .with_projection_indices(projection.map(|p| p.to_vec()))?
            .with_file_groups(self.groups.clone())
            .build();
        Ok(DataSourceExec::from_data_source(conf))
    }
}

fn slice_file_to_partitioned(slice_file: &SliceFile, partition_cols: &[FieldPair]) -> R<PartitionedFile> {
    let path = uri_path(&slice_file.uri)?;
    let mut pf = PartitionedFile::new(path, slice_file.size);
    if let Some(r) = &slice_file.range {
        let (a, b) = r.bounds();
        pf = pf.with_range(a as i64, b as i64);
    }
    let pv: Vec<ScalarValue> = partition_cols
        .iter()
        .map(|(n, _)| ScalarValue::Utf8(slice_file.partition.get(n).cloned()))
        .collect();
    if !pv.is_empty() {
        pf = pf.with_partition_values(pv);
    }
    Ok(pf)
}

pub(crate) fn group_of(slice: &Slice, partition_cols: &[FieldPair]) -> R<FileGroup> {
    let mut files = Vec::with_capacity(slice.files.len());
    for f in &slice.files {
        files.push(slice_file_to_partitioned(f, partition_cols)?);
    }
    Ok(FileGroup::new(files))
}

// ---- plan walk helpers ----------------------------------------------------

fn is_exchange(name: &str) -> bool {
    matches!(name, "RepartitionExec" | "CoalescePartitionsExec" | "SortPreservingMergeExec" | "CoalesceGroupsExec")
}

/// Depth-first enumeration of the plan's `DataSourceExec` nodes.
fn scans(plan: &Arc<dyn ExecutionPlan>, out: &mut Vec<Arc<dyn ExecutionPlan>>) {
    if plan.downcast_ref::<DataSourceExec>().is_some() {
        out.push(plan.clone());
    }
    for c in plan.children() {
        scans(c, out);
    }
}

fn file_groups_of(exec: &DataSourceExec) -> Option<Vec<FileGroup>> {
    exec.data_source().downcast_ref::<FileScanConfig>().map(|c| c.file_groups.clone())
}

/// The scan that covers the driving table: its file groups hold paths that
/// appear in the driving table's slice list.
fn is_driving_scan(plan: &Arc<dyn ExecutionPlan>, uris: &HashSet<String>) -> bool {
    let Some(exec) = plan.downcast_ref::<DataSourceExec>() else {
        return false;
    };
    let Some(groups) = file_groups_of(exec) else {
        return false;
    };
    let hit = groups.iter().flat_map(|g| g.iter()).any(|f| uris.contains(&f.path().to_string()));
    hit
}

/// Normalize a uri to the path form `PartitionedFile` stores: the object
/// store path keeps no leading slash.
fn norm_path(uri: &str) -> R<String> {
    Ok(object_store::path::Path::from(uri_path(uri)?).to_string())
}

/// Rebuild a plan node with new children.
fn with_children(plan: &Arc<dyn ExecutionPlan>, children: Vec<Arc<dyn ExecutionPlan>>) -> R<Arc<dyn ExecutionPlan>> {
    use datafusion::physical_plan::execution_plan::{ChildrenPropertiesMode, ReplaceChildrenOptions};
    plan.clone()
        .replace_children(children, ReplaceChildrenOptions::new(ChildrenPropertiesMode::Recompute))
        .map_err(|e| Fail::query(format!("plan rebuild: {e}")))
}

/// Replace the file groups of every `DataSourceExec` in a subtree with the
/// groups `fill` returns (None leaves the node alone).
fn rewrite_scans(plan: &Arc<dyn ExecutionPlan>, fill: &mut dyn FnMut(usize, &FileScanConfig) -> Option<Vec<FileGroup>>) -> R<Arc<dyn ExecutionPlan>> {
    let mut counter = 0usize;
    rewrite_scans_idx(plan, &mut counter, fill)
}

fn rewrite_scans_idx(
    plan: &Arc<dyn ExecutionPlan>,
    counter: &mut usize,
    fill: &mut dyn FnMut(usize, &FileScanConfig) -> Option<Vec<FileGroup>>,
) -> R<Arc<dyn ExecutionPlan>> {
    let mut new_children = Vec::with_capacity(plan.children().len());
    for c in plan.children() {
        new_children.push(rewrite_scans_idx(c, counter, fill)?);
    }
    let rebuilt = with_children(plan, new_children)?;
    if let Some(exec) = rebuilt.downcast_ref::<DataSourceExec>() {
        let idx = *counter;
        *counter += 1;
        if let Some(conf) = exec.data_source().downcast_ref::<FileScanConfig>() {
            if let Some(groups) = fill(idx, conf) {
                let mut c2 = conf.clone();
                c2.output_partitioning = Some(datafusion::physical_plan::Partitioning::UnknownPartitioning(groups.len()));
                c2.file_groups = groups;
                return Ok(DataSourceExec::from_data_source(c2));
            }
        }
    }
    Ok(rebuilt)
}

/// The lowest exchange node above the driving scan. Returns its position as
/// a path of child indexes from the root. The cut is the lowest, not the
/// topmost: a `SortPreservingMergeExec` over a `RepartitionExec` over a
/// partial aggregate cuts at the repartition so the map keeps the whole
/// subtree below it.
fn has_driving(plan: &Arc<dyn ExecutionPlan>, uris: &HashSet<String>) -> bool {
    if is_driving_scan(plan, uris) {
        return true;
    }
    plan.children().iter().any(|c| has_driving(c, uris))
}

/// One leading exchange node off a subtree root (`RepartitionExec` /
/// `CoalescePartitionsExec`), gone. Used under a broadcast join: the
/// repartitions that fed the partitioned form serve no purpose once one
/// side is collected, and the probe side's would be found by the cut.
fn strip_exchange_head(plan: &Arc<dyn ExecutionPlan>) -> Arc<dyn ExecutionPlan> {
    if is_exchange(plan.name()) {
        if let Some(c) = plan.children().first() {
            return (*c).clone();
        }
    }
    plan.clone()
}

/// Non-driving tables are broadcast by definition: a hash join between the
/// driving table and one of them runs inside the map, each slice probed
/// against the whole small side. DataFusion's own broadcast path needs file
/// statistics it cannot collect from our formats, so partitioned joins are
/// rewritten to `CollectLeft` with the small side collected.
fn broadcast_joins(plan: &Arc<dyn ExecutionPlan>, uris: &HashSet<String>) -> R<Arc<dyn ExecutionPlan>> {
    use datafusion::physical_plan::joins::{HashJoinExec, PartitionMode};
    let children: Vec<Arc<dyn ExecutionPlan>> = plan
        .children()
        .iter()
        .map(|c| broadcast_joins(*c, uris))
        .collect::<R<_>>()?;
    let plan = with_children(plan, children)?;
    let Some(hj) = plan.downcast_ref::<HashJoinExec>() else {
        return Ok(plan);
    };
    if hj.partition_mode() == &PartitionMode::CollectLeft {
        return Ok(plan);
    }
    let ld = has_driving(hj.left(), uris);
    let rd = has_driving(hj.right(), uris);
    let new: Arc<dyn ExecutionPlan> = if ld && !rd {
        // The small side moves to the collected (build) left.
        hj.swap_inputs(PartitionMode::CollectLeft)
            .map_err(|e| Fail::query(format!("broadcast join: {e}")))?
    } else if !ld && rd {
        Arc::new(
            hj.builder()
                .with_partition_mode(PartitionMode::CollectLeft)
                .build()
                .map_err(|e| Fail::query(format!("broadcast join: {e}")))?,
        )
    } else {
        return Ok(plan);
    };
    let stripped: Vec<Arc<dyn ExecutionPlan>> = new.children().iter().map(|c| strip_exchange_head(*c)).collect();
    with_children(&new, stripped)
}

fn find_cut(plan: &Arc<dyn ExecutionPlan>, uris: &HashSet<String>, path: &mut Vec<usize>) -> bool {
    for (i, c) in plan.children().iter().enumerate() {
        if !has_driving(c, uris) {
            continue;
        }
        path.push(i);
        if find_cut(c, uris, path) {
            return true;
        }
        path.pop();
    }
    is_exchange(plan.name()) && has_driving(plan, uris)
}

fn node_at<'a>(plan: &'a Arc<dyn ExecutionPlan>, path: &[usize]) -> Arc<dyn ExecutionPlan> {
    let mut p = plan.clone();
    for &i in path {
        p = p.children()[i].clone();
    }
    p
}

/// Replace the node at `path` with `sub`, and every node's children above it.
fn replace_at(plan: &Arc<dyn ExecutionPlan>, path: &[usize], sub: Arc<dyn ExecutionPlan>) -> R<Arc<dyn ExecutionPlan>> {
    if path.is_empty() {
        return Ok(sub);
    }
    let mut children: Vec<Arc<dyn ExecutionPlan>> = plan.children().into_iter().cloned().collect();
    children[path[0]] = replace_at(&children[path[0]].clone(), &path[1..], sub)?;
    with_children(plan, children)
}

/// An Arrow-IPC scan hole for the reduce fragment: the map outputs go here.
fn arrow_scan(schema: SchemaRef) -> R<Arc<dyn ExecutionPlan>> {
    let fmt = crate::sql::format_for("arrow", "x.arrow")?;
    let source = fmt.file_source(TableSchema::from(schema));
    let conf = FileScanConfigBuilder::new(ObjectStoreUrl::local_filesystem(), source).build();
    Ok(DataSourceExec::from_data_source(conf))
}

// ---- volatility / clock -----------------------------------------------------

/// Walk every logical-plan expression: report volatile functions and
/// clock-reading functions by name.
pub(crate) fn scan_functions(plan: &LogicalPlan) -> (bool, bool) {
    let mut volatile = false;
    let mut clocky = false;
    let _ = plan.apply(|p| {
        for e in p.expressions() {
            let _ = e.apply(|ex| {
                if let Expr::ScalarFunction(ScalarFunction { func, .. }) = ex {
                    if matches!(func.signature().volatility, datafusion::logical_expr::Volatility::Volatile) {
                        volatile = true;
                    }
                    if TIME_FUNCS.contains(&func.name()) {
                        clocky = true;
                    }
                }
                Ok(datafusion::common::tree_node::TreeNodeRecursion::Continue)
            });
        }
        Ok(datafusion::common::tree_node::TreeNodeRecursion::Continue)
    });
    (volatile, clocky)
}

// ---- partition pruning ------------------------------------------------------

/// Collect conjuncts that mention only `partition_cols` of the driving
/// table. Read from the logical plan's Filter nodes.
fn partition_conjuncts(plan: &LogicalPlan, partition_cols: &HashSet<String>) -> Vec<Expr> {
    let mut out = Vec::new();
    fn split_and(e: &Expr, out: &mut Vec<Expr>) {
        if let Expr::BinaryExpr(b) = e {
            if b.op == datafusion::logical_expr::Operator::And {
                split_and(&b.left, out);
                split_and(&b.right, out);
                return;
            }
        }
        out.push(e.clone());
    }
    let _ = plan.apply(|p| {
        let mut add = |e: &Expr| {
            let mut parts = Vec::new();
            split_and(e, &mut parts);
            for c in parts {
                let cols: HashSet<String> = c
                    .column_refs()
                    .into_iter()
                    .map(|col| col.name().to_string())
                    .collect();
                if !cols.is_empty() && cols.iter().all(|n| partition_cols.contains(n)) {
                    out.push(c);
                }
            }
        };
        if let LogicalPlan::Filter(f) = p {
            add(&f.predicate);
        }
        if let LogicalPlan::TableScan(t) = p {
            for e in &t.filters {
                add(e);
            }
        }
        Ok(datafusion::common::tree_node::TreeNodeRecursion::Continue)
    });
    out
}

/// The driving table's declared schema as a `DFSchema` qualified by its
/// table name, for evaluating `t.col` conjuncts.
fn qualified_schema(t: &crate::spec::SpecTable) -> R<DFSchema> {
    let schema = schema_of(t)?;
    let tr = datafusion::common::TableReference::bare(t.name.as_str());
    let fields: Vec<(Option<datafusion::common::TableReference>, FieldRef)> =
        schema.fields().iter().map(|f| (Some(tr.clone()), f.clone())).collect();
    DFSchema::new_with_metadata(fields, HashMap::new()).map_err(|e| Fail::query(format!("schema: {e}")))
}

/// A slice stays when every partition conjunct evaluates to true on its
/// partition values. Unknown or undecidable keeps the slice.
fn keeps_slice(conjuncts: &[Expr], schema: &DFSchema, slice: &Slice, state: &datafusion::execution::session_state::SessionState, partition_cols: &HashSet<String>) -> R<bool> {
    use datafusion::physical_expr::planner::create_physical_expr;
    let mut fields = Vec::new();
    let mut arrays: Vec<Arc<dyn arrow::array::Array>> = Vec::new();
    let plain: Schema = schema.as_arrow().clone();
    for f in plain.fields() {
        fields.push(f.clone());
        if partition_cols.contains(f.name()) {
            let v = slice
                .files
                .first()
                .and_then(|sf| sf.partition.get(f.name()))
                .cloned();
            arrays.push(match f.data_type() {
                DataType::Int64 => Arc::new(arrow::array::Int64Array::from(vec![v.as_deref().and_then(|s| s.parse().ok())])),
                DataType::Float64 => Arc::new(arrow::array::Float64Array::from(vec![v.as_deref().and_then(|s| s.parse().ok())])),
                _ => Arc::new(arrow::array::StringArray::from(vec![v])),
            });
        } else {
            arrays.push(arrow::array::new_null_array(f.data_type(), 1));
        }
    }
    let batch = RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays)?;
    for e in conjuncts {
        let pe = create_physical_expr(e, schema, state.execution_props(), &PhysicalPlanningContext::default())
            .map_err(|er| Fail::query(format!("partition predicate: {er}")))?;
        let v = pe.evaluate(&batch).map_err(|er| Fail::query(format!("partition predicate: {er}")))?;
        let arr = v.into_array(1).map_err(|er| Fail::query(format!("partition predicate: {er}")))?;
        let b = arrow::array::cast::as_boolean_array(&arr).value(0);
        if !b {
            return Ok(false);
        }
    }
    Ok(true)
}

// ---- the command ------------------------------------------------------------

pub fn cmd_plan(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let spec_path = args.req("spec")?;
    let slices_path = args.req("slices")?;
    let out = args.req("out")?;
    sql::runtime().block_on(run_plan(&spec_path, &slices_path, &out))
}

async fn run_plan(spec_path: &str, slices_path: &str, out_dir: &str) -> R<()> {
    let (spec, spec_bytes) = Spec::read(spec_path)?;
    let slices = Slices::read(slices_path)?;
    std::fs::create_dir_all(out_dir)?;

    // The driving table is the spec table with the most sliced bytes.
    let mut driving = "";
    let mut driving_bytes = 0u64;
    for t in &spec.tables {
        let b: u64 = slices.table(&t.name).map(|st| st.slices.iter().flat_map(|s| s.files.iter()).map(|f| f.size).sum()).unwrap_or(0);
        if b > driving_bytes || (driving.is_empty() && b > 0) {
            driving = &t.name;
            driving_bytes = b;
        }
    }
    if driving.is_empty() {
        driving = spec.tables.first().map(|t| t.name.as_str()).unwrap_or("");
    }
    let driving_table = spec.tables.iter().find(|t| t.name == driving).ok_or_else(|| Fail::usage("spec names no tables"))?;
    let driving_slices = slices.table(driving).map(|t| t.slices.clone()).unwrap_or_default();
    let n_slices = driving_slices.len().max(1);

    let whole_below = spec.opt_u64("whole_below", WHOLE_BELOW)?;
    let shape_req = spec.opts.get("shape").map(String::as_str).unwrap_or("auto");
    let mut shape = match shape_req {
        "whole" | "map-reduce" => shape_req.to_string(),
        "auto" => {
            if driving_bytes < whole_below {
                "whole".to_string()
            } else {
                "map-reduce".to_string()
            }
        }
        other => return Err(Fail::usage(format!("spec opt shape {other}: want auto|whole|map-reduce"))),
    };

    // Build the session. A map-reduce plan is built with one partition per
    // slice; a whole plan is single-partition.
    let tp = if shape == "map-reduce" { n_slices } else { 1 };
    let ctx = sql::session(tp, None, 0)?;

    // Register tables: the driving table gets one file group per slice.
    let mut driving_uris: HashSet<String> = HashSet::new();
    for u in driving_slices.iter().flat_map(|s| s.files.iter().map(|f| f.uri.as_str())) {
        driving_uris.insert(norm_path(u)?);
    }
    for t in &spec.tables {
        if t.name == driving {
            let schema = schema_of(t)?;
            // A partition column that the files already carry is read from
            // the data, not substituted with the directory label — only a
            // column missing from the schema is appended as a partition col.
            let pcols: Vec<FieldPair> = t
                .partition_cols
                .iter()
                .filter(|n| schema.field_with_name(n).is_err())
                .map(|n| (n.clone(), ScalarValue::Utf8(None)))
                .collect();
            let mut groups = Vec::with_capacity(driving_slices.len());
            for s in &driving_slices {
                groups.push(group_of(s, &pcols)?);
            }
            let provider = SlicedTable {
                schema: schema.clone(),
                format: sql::format_for(&t.format, t.uris.first().map(String::as_str).unwrap_or(""))?,
                groups,
                partition_cols: pcols,
            };
            ctx.register_table(&t.name, Arc::new(provider)).map_err(|e| Fail::query(format!("register {}: {e}", t.name)))?;
        } else {
            sql::register_uri(&ctx, &t.name, &t.uris, &t.format, &t.partition_cols).await?;
        }
    }

    // Plan on the SessionState directly: `SessionContext::state()` restamps
    // `query_execution_start_time` with the wall clock, which would erase
    // `as_of`.
    let mut state = ctx.state();
    if !spec.as_of.is_empty() {
        let t = chrono_free_parse(&spec.as_of)?;
        state.execution_props_mut().query_execution_start_time = Some(t);
    }
    let sql_text = spec.bound_sql()?;
    let logical = state.create_logical_plan(&sql_text).await?;
    let (volatile, clocky) = scan_functions(&logical);
    if clocky && spec.as_of.is_empty() {
        return Err(Fail::query("the query reads the clock (now()/current_date); set as_of in the spec so the value is part of the query hash"));
    }
    let plan = state.create_physical_plan(&logical).await?;
    // Joins between the driving table and a declared table run inside the
    // map as broadcasts; the rewrite must precede the exchange cut.
    let plan = if shape == "map-reduce" {
        broadcast_joins(&plan, &driving_uris)?
    } else {
        plan
    };
    let explain = datafusion::physical_plan::displayable(plan.as_ref()).indent(false).to_string();

    // Partition pruning: which slices pass the driving table's partition
    // conjuncts.
    let partition_cols: HashSet<String> = driving_table.partition_cols.iter().cloned().collect();
    let conjuncts = partition_conjuncts(&logical, &partition_cols);
    let mut kept: Vec<String> = Vec::new();
    let mut pruned = 0u64;
    // The conjuncts reference `<table>.<col>`; the evaluation schema is the
    // driving table's declared schema qualified by its name.
    let dfschema = qualified_schema(driving_table)?;
    if !conjuncts.is_empty() && !partition_cols.is_empty() {
        for s in &driving_slices {
            if keeps_slice(&conjuncts, &dfschema, s, &state, &partition_cols)? {
                kept.push(s.id.clone());
            } else {
                pruned += 1;
            }
        }
    } else {
        kept = driving_slices.iter().map(|s| s.id.clone()).collect();
    }

    // Cut at the first exchange above the driving scan.
    let mut cut: Option<Vec<usize>> = None;
    if shape == "map-reduce" {
        let mut path = Vec::new();
        if find_cut(&plan, &driving_uris, &mut path) {
            cut = Some(path);
        } else if shape_req == "auto" {
            shape = "whole".to_string();
        }
    }

    let mut stages = Vec::new();
    let mut frag_files: Vec<(String, Vec<u8>)> = Vec::new();

    if shape == "whole" {
        // One stage, no holes: the scans carry their real file lists.
        let one = collapse_groups(&plan)?;
        let bytes = datafusion_proto::bytes::physical_plan_to_bytes(one).map_err(|e| Fail::query(format!("serialize: {e}")))?;
        let frag = crate::spec::write_fragment(&FragHeader { abi: ABI.to_string(), holes: vec![] }, &bytes)?;
        frag_files.push(("frag-whole.bin".to_string(), frag.clone()));
        stages.push(serde_json::json!({
            "id": "whole", "kind": "whole", "fragment": hex(blake3::hash(&frag).as_bytes()),
            "inputs": [], "batch_rows": 4096,
            "explain": explain.lines().next().unwrap_or(""),
        }));
    } else {
        // Map: the subtree below the exchange, with the driving scan emptied.
        let (map_sub, reduce_plan, map_explain, reduce_explain) = if let Some(p) = &cut {
            let exch = node_at(&plan, p);
            let child: Arc<dyn ExecutionPlan> = exch.children().first().map(|c| (*c).clone()).ok_or_else(|| Fail::query("exchange without input"))?;
            let scan = arrow_scan(child.schema())?;
            let upper = if exch.name() == "SortPreservingMergeExec" {
                let merged = with_children(&exch, vec![scan])?;
                replace_at(&plan, p, merged)?
            } else {
                replace_at(&plan, p, scan)?
            };
            let me = subtree_explain(&child);
            let re = subtree_explain(&exch);
            (child, upper, me, re)
        } else {
            // Forced map-reduce with no exchange: the whole plan is the map,
            // the reduce is the arrow scan alone.
            (plan.clone(), arrow_scan(plan.schema())?, explain.clone(), "arrow scan".to_string())
        };

        let map_emptied = rewrite_scans(&map_sub, &mut |_idx, conf| {
            if conf.file_groups.iter().flat_map(|g| g.iter()).any(|f| driving_uris.contains(&f.path().to_string())) {
                Some(vec![])
            } else {
                None
            }
        })?;
        // Count scans to name the hole.
        let mut map_scans = Vec::new();
        scans(&map_emptied, &mut map_scans);
        let hole_idx = map_scans
            .iter()
            .position(|s| file_groups_of(s.downcast_ref::<DataSourceExec>().unwrap()).map(|g| g.is_empty()).unwrap_or(false))
            .ok_or_else(|| Fail::query("map fragment: could not locate the emptied scan"))?;
        let map_bytes = datafusion_proto::bytes::physical_plan_to_bytes(map_emptied).map_err(|e| Fail::query(format!("serialize map: {e}")))?;
        let map_frag = crate::spec::write_fragment(
            &FragHeader { abi: ABI.to_string(), holes: vec![Hole { scan: hole_idx, bind: "slice".into(), table: driving.to_string() }] },
            &map_bytes,
        )?;
        frag_files.push(("frag-map.bin".to_string(), map_frag.clone()));

        let mut red_scans = Vec::new();
        scans(&reduce_plan, &mut red_scans);
        let red_hole = red_scans
            .iter()
            .position(|s| file_groups_of(s.downcast_ref::<DataSourceExec>().unwrap()).map(|g| g.is_empty()).unwrap_or(false))
            .ok_or_else(|| Fail::query("reduce fragment: could not locate the input scan"))?;
        let red_bytes = datafusion_proto::bytes::physical_plan_to_bytes(reduce_plan).map_err(|e| Fail::query(format!("serialize reduce: {e}")))?;
        let red_frag = crate::spec::write_fragment(
            &FragHeader { abi: ABI.to_string(), holes: vec![Hole { scan: red_hole, bind: "stage:map".into(), table: String::new() }] },
            &red_bytes,
        )?;
        frag_files.push(("frag-result.bin".to_string(), red_frag.clone()));

        let broadcast: Vec<serde_json::Value> = spec
            .tables
            .iter()
            .filter(|t| t.name != driving)
            .map(|t| serde_json::json!(t.name))
            .collect();
        stages.push(serde_json::json!({
            "id": "map", "kind": "map", "fragment": hex(blake3::hash(&map_frag).as_bytes()),
            "driving": driving, "reads": broadcast, "buckets": 1,
            "explain": map_explain.lines().take(4).collect::<Vec<_>>().join(" | "),
        }));
        stages.push(serde_json::json!({
            "id": "result", "kind": "reduce", "fragment": hex(blake3::hash(&red_frag).as_bytes()),
            "inputs": ["map"], "batch_rows": 4096,
            "explain": reduce_explain.lines().take(4).collect::<Vec<_>>().join(" | "),
        }));
    }

    for (name, bytes) in &frag_files {
        std::fs::write(std::path::Path::new(out_dir).join(name), bytes)?;
    }
    // The task declares every standard fragment name; a shape leaves the
    // files it does not use empty so the declared outs exist either way.
    for name in ["frag-whole.bin", "frag-map.bin", "frag-result.bin"] {
        if !frag_files.iter().any(|(n, _)| n == name) {
            std::fs::write(std::path::Path::new(out_dir).join(name), b"")?;
        }
    }

    let schema_json: Vec<serde_json::Value> = plan
        .schema()
        .fields()
        .iter()
        .map(|f| serde_json::json!({"name": f.name(), "type": format!("{}", f.data_type()), "nullable": f.is_nullable()}))
        .collect();
    let tables_json: Vec<serde_json::Value> = spec
        .tables
        .iter()
        .map(|t| {
            let kh = if t.name == driving {
                (kept.clone(), pruned)
            } else {
                let ids: Vec<String> = slices
                    .table(&t.name)
                    .map(|st| st.slices.iter().map(|s| s.id.clone()).collect())
                    .unwrap_or_else(|| t.uris.clone());
                (ids, 0)
            };
            serde_json::json!({
                "name": t.name,
                "role": if t.name == driving { "driving" } else { "broadcast" },
                "format": t.format,
                "schema_hash": hex(&sha2::Sha256::digest(format!("{:?}", schema_of(t).map(|s| s.fields().clone()).unwrap_or_default()).as_bytes())),
                "kept": kh.0,
                "pruned": kh.1,
            })
        })
        .collect();
    let plan_json = serde_json::json!({
        "v": 1,
        "abi": ABI,
        "query": Spec::hash_of(&spec_bytes),
        "shape": shape,
        "volatile": volatile,
        "schema": schema_json,
        "tables": tables_json,
        "stages": stages,
        "explain": explain,
    });
    std::fs::write(std::path::Path::new(out_dir).join("plan.json"), serde_json::to_string_pretty(&plan_json)? + "\n")?;
    println!("{}", serde_json::json!({"plan": format!("{out_dir}/plan.json"), "shape": shape, "stages": stages.len(), "volatile": volatile}));
    Ok(())
}

/// Every scan collapses to a single file group: exec runs partition 0 only.
fn collapse_groups(plan: &Arc<dyn ExecutionPlan>) -> R<Arc<dyn ExecutionPlan>> {
    rewrite_scans(plan, &mut |_idx, conf| {
        let all: Vec<PartitionedFile> = conf.file_groups.iter().flat_map(|g| g.iter().cloned()).collect();
        if all.is_empty() {
            None
        } else {
            Some(vec![FileGroup::new(all)])
        }
    })
}

fn subtree_explain(p: &Arc<dyn ExecutionPlan>) -> String {
    datafusion::physical_plan::displayable(p.as_ref()).indent(false).to_string()
}

pub(crate) fn schema_of(t: &crate::spec::SpecTable) -> R<SchemaRef> {
    if t.schema.is_empty() {
        return Err(Fail::usage(format!("table {} needs a declared schema in this build", t.name)));
    }
    let mut fields = Vec::new();
    for c in &t.schema {
        fields.push(Field::new(&c.name, parse_type(&c.ty)?, true));
    }
    Ok(Arc::new(Schema::new(fields)))
}

fn parse_type(ty: &str) -> R<DataType> {
    Ok(match ty {
        "Int64" | "int64" | "int" | "bigint" => DataType::Int64,
        "Int32" | "int32" => DataType::Int32,
        "Float64" | "float64" | "double" | "float" => DataType::Float64,
        "Utf8" | "utf8" | "text" | "string" | "String" => DataType::Utf8,
        "Boolean" | "bool" => DataType::Boolean,
        "Date32" | "date" => DataType::Date32,
        "Timestamp(ms)" | "timestamp_ms" => DataType::Timestamp(arrow::datatypes::TimeUnit::Millisecond, None),
        other => return Err(Fail::usage(format!("column type {other}: want Int64|Float64|Utf8|Boolean|Date32|Timestamp(ms)"))),
    })
}

/// ISO-8601 / RFC 3339 → the query start time the session uses for now().
pub(crate) fn chrono_free_parse(s: &str) -> R<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&chrono::Utc))
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").or_else(|_| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").map(|d| d.and_hms_opt(0, 0, 0).unwrap()))
                .map(|n| chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(n, chrono::Utc))
        })
        .map_err(|e| Fail::usage(format!("as_of {s}: not ISO-8601 ({e})")))
}

use arrow::datatypes::Field;
use arrow::record_batch::RecordBatch;
use datafusion::common::ScalarValue;
use datafusion::logical_expr::LogicalPlan;
use sha2::Digest;
