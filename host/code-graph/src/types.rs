//! Shared serializable data types for `literate-code-graph` and `nina-map`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Schema version stored in `meta.schema_version`. Bump when changing table columns.
pub const SCHEMA_VERSION: &str = "2";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRecord {
    pub path: String,
    pub lang: String,
    pub subsystem: String,
    pub loc: usize,
    pub mtime: i64,
    pub size: u64,
    pub sha256: String,
    pub summary: String,
    pub headings: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolRecord {
    pub id: String,
    pub file_path: String,
    pub name: String,
    pub kind: String,
    pub line: usize,
    pub signature: String,
    pub doc: String,
    pub lang: String,
    pub is_pub: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdgeRecord {
    pub src_type: String,
    pub src_id: String,
    pub dst_type: String,
    pub dst_id: String,
    pub edge_kind: String,
    pub file_path: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecRuleRecord {
    pub rule_id: String,
    pub file_path: String,
    pub line: usize,
    pub title: String,
    pub level: String,
    pub chapter: String,
}

#[derive(Debug, Clone, Default)]
pub struct FileExtraction {
    pub summary: String,
    pub headings: Vec<String>,
    pub symbols: Vec<SymbolRecord>,
    pub edges: Vec<EdgeRecord>,
    pub spec_rules: Vec<SpecRuleRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractStats {
    pub mode: String,
    pub repo_root: String,
    pub db_path: String,
    pub scanned_files: usize,
    pub indexed_files: usize,
    pub skipped_files: usize,
    pub removed_files: usize,
    pub total_files: usize,
    pub total_loc: usize,
    pub total_symbols: usize,
    pub total_edges: usize,
    pub total_spec_rules: usize,
    pub cargo_crates: usize,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct QueryOptions {
    pub lang: Option<String>,
    pub subsystem: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdgeRef {
    pub kind: String,
    pub target: String,
    pub file_path: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryHit {
    pub hit_type: String,
    pub name: String,
    pub kind: String,
    pub file_path: String,
    pub line: usize,
    pub lang: String,
    pub subsystem: String,
    pub is_pub: bool,
    pub score: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vector_score: Option<f64>,
    pub signature: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doc: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub callers: Vec<EdgeRef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub callees: Vec<EdgeRef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spec_rules: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tsgen_source: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tsgen_outputs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryReport {
    pub query: String,
    pub total_hits: usize,
    pub hits: Vec<QueryHit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffectedNode {
    pub node_type: String,
    pub id: String,
    pub file_path: String,
    pub lang: String,
    pub subsystem: String,
    pub depth: usize,
    pub via_edge: String,
    pub via_source: String,
    pub is_test: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffectedReport {
    pub target: String,
    pub max_depth: usize,
    pub seeds: Vec<String>,
    pub total_affected: usize,
    pub affected_files: usize,
    pub affected_tests: usize,
    pub affected_subsystems: Vec<String>,
    pub affected_spec_rules: Vec<String>,
    pub tsgen_bridges: Vec<String>,
    pub nodes: Vec<AffectedNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubItem {
    pub id: String,
    pub file_path: String,
    pub lang: String,
    pub subsystem: String,
    pub in_degree: usize,
    pub out_degree: usize,
    pub loc: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubsystemLink {
    pub from: String,
    pub to: String,
    pub edges: usize,
    pub edge_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubsystemSummary {
    pub subsystem: String,
    pub files: usize,
    pub loc: usize,
    pub symbols: usize,
    pub primary_lang: String,
    pub languages: BTreeMap<String, usize>,
    pub in_edges: usize,
    pub out_edges: usize,
    pub spec_impls: usize,
    pub spec_verifies: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoundaryMetric {
    pub boundary: String,
    pub edge_kind: String,
    pub count: usize,
    pub source_langs: String,
    pub target_langs: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecChapterCoverage {
    pub chapter: String,
    pub rules: usize,
    pub impl_covered: usize,
    pub verify_covered: usize,
    pub effective_impl_covered: usize,
    pub effective_verify_covered: usize,
    pub impl_sites: usize,
    pub verify_sites: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapReport {
    pub scope: String,
    pub total_files: usize,
    pub total_loc: usize,
    pub corpus_files: usize,
    pub corpus_loc: usize,
    pub total_symbols: usize,
    pub total_edges: usize,
    pub total_spec_rules: usize,
    pub spec_impl_pct: f64,
    pub spec_verify_pct: f64,
    pub spec_effective_impl_pct: f64,
    pub spec_effective_verify_pct: f64,
    pub subsystems: Vec<SubsystemSummary>,
    pub boundaries: Vec<BoundaryMetric>,
    pub top_hubs: Vec<HubItem>,
    pub cross_links: Vec<SubsystemLink>,
    pub spec_chapters: Vec<SpecChapterCoverage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecSite {
    pub file_path: String,
    pub line: usize,
    pub lang: String,
    pub subsystem: String,
    pub symbol: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecRuleDetail {
    pub rule_id: String,
    pub defined_in: Option<String>,
    pub line: Option<usize>,
    pub title: String,
    pub level: String,
    pub chapter: String,
    pub refines: Vec<String>,
    pub refined_by: Vec<String>,
    pub impl_sites: Vec<SpecSite>,
    pub verify_sites: Vec<SpecSite>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecQueryReport {
    pub query: String,
    pub rules: Vec<SpecRuleDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphStats {
    pub repo_root: String,
    pub db_path: String,
    pub db_bytes: u64,
    pub last_indexed_unix_ms: u64,
    pub last_extract_ms: u64,
    pub files: usize,
    pub loc: usize,
    pub symbols: usize,
    pub edges: usize,
    pub spec_rules: usize,
    pub spec_impl_covered: usize,
    pub spec_verify_covered: usize,
    pub spec_effective_impl_covered: usize,
    pub spec_effective_verify_covered: usize,
    pub spec_impl_pct: f64,
    pub spec_verify_pct: f64,
    pub spec_effective_impl_pct: f64,
    pub spec_effective_verify_pct: f64,
    pub corpus_files: usize,
    pub corpus_loc: usize,
    pub vector_files: usize,
    pub vector_dim: usize,
    pub files_by_lang: BTreeMap<String, usize>,
    pub loc_by_lang: BTreeMap<String, usize>,
    pub symbols_by_kind: BTreeMap<String, usize>,
    pub edges_by_kind: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorPoint {
    pub path: String,
    pub lang: String,
    pub subsystem: String,
    pub loc: usize,
    pub in_degree: usize,
    pub x: f64,
    pub y: f64,
    pub cluster_id: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorCluster {
    pub cluster_id: usize,
    pub label: String,
    pub dominant_subsystem: String,
    pub primary_lang: String,
    pub files: usize,
    pub loc: usize,
    pub cx: f64,
    pub cy: f64,
    pub top_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicatePair {
    pub file_a: String,
    pub file_b: String,
    pub lang_a: String,
    pub lang_b: String,
    pub subsystem_a: String,
    pub subsystem_b: String,
    pub loc_a: usize,
    pub loc_b: usize,
    pub similarity: f64,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepeatedStub {
    pub name: String,
    pub kind: String,
    pub subsystem: String,
    pub file_count: usize,
    pub sample_signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefactorManifest {
    pub ts_shim_files: usize,
    pub tsgen_files: usize,
    pub corpus_files: usize,
    pub corpus_loc: usize,
    pub repeated_extern_stubs: Vec<RepeatedStub>,
    pub duplicated_extern_fns: Vec<RepeatedStub>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DupesReport {
    pub min_similarity: f64,
    pub cross_lang_only: bool,
    pub scanned_files: usize,
    pub total_pairs: usize,
    pub pairs: Vec<DuplicatePair>,
    pub manifest: RefactorManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftOutlier {
    pub file_path: String,
    pub lang: String,
    pub current_subsystem: String,
    pub suggested_subsystem: String,
    pub own_similarity: f64,
    pub suggested_similarity: f64,
    pub margin: f64,
    pub loc: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SplitModule {
    pub module_hint: String,
    pub symbol_count: usize,
    pub sample_symbols: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GodFileSplit {
    pub file_path: String,
    pub lang: String,
    pub subsystem: String,
    pub loc: usize,
    pub in_degree: usize,
    pub out_degree: usize,
    pub symbol_count: usize,
    pub suggested_modules: Vec<SplitModule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftReport {
    pub scanned_subsystems: usize,
    pub outliers: Vec<DriftOutlier>,
    pub god_file_splits: Vec<GodFileSplit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecCandidate {
    pub file_path: String,
    pub lang: String,
    pub subsystem: String,
    pub similarity: f64,
    pub top_symbol: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecSuggestion {
    pub rule_id: String,
    pub chapter: String,
    pub level: String,
    pub title: String,
    pub missing: String,
    pub impl_candidates: Vec<SpecCandidate>,
    pub verify_candidates: Vec<SpecCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestSpecReport {
    pub chapter_filter: Option<String>,
    pub total_uncovered: usize,
    pub suggestions: Vec<SpecSuggestion>,
}
