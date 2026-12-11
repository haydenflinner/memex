//! `literate-code-graph` — Nina-native incremental code knowledge graph, SQLite FTS5 hybrid
//! search, multi-hop cross-language blast radius, and live `.memex` repository architecture map.

pub mod analyze;
pub mod export_lit;
pub mod extract;
pub mod impact;
pub mod index;
pub mod map;
pub mod query;
pub mod schema;
pub mod types;
pub mod vectors;

use crate::extract::walk::sha256_hex;
use crate::types::{
    AffectedReport, DriftReport, DupesReport, ExtractStats, GraphStats, MapReport, QueryOptions,
    QueryReport, SpecQueryReport, SuggestSpecReport, VectorCluster, VectorPoint,
};
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Compute the default persistent SQLite cache path:
/// `~/.cache/nina-code-graph/<repo-hash>.sqlite`.
pub fn default_db_path(repo_root: &Path) -> PathBuf {
    let canonical = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let hash = sha256_hex(canonical.to_string_lossy().as_bytes());
    let short = &hash[..16];
    let cache_base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    cache_base
        .join("nina-code-graph")
        .join(format!("{short}.sqlite"))
}

/// Walk upward from `start` to locate a git repository root (directory containing `.git`).
pub fn find_repo_root(start: &Path) -> PathBuf {
    let mut curr = fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
    loop {
        if curr.join(".git").exists() {
            return curr;
        }
        if !curr.pop() {
            return fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
        }
    }
}

/// Handle to a persistent SQLite code knowledge graph for one repository.
pub struct CodeGraph {
    repo_root: PathBuf,
    db_path: PathBuf,
    conn: Connection,
}

impl CodeGraph {
    /// Open (or create) the code knowledge graph database for `repo_root`.
    pub fn open(repo_root: impl AsRef<Path>, db_override: Option<&Path>) -> Result<Self, String> {
        let repo_root = fs::canonicalize(repo_root.as_ref())
            .unwrap_or_else(|_| repo_root.as_ref().to_path_buf());
        let db_path = match db_override {
            Some(p) => p.to_path_buf(),
            None => default_db_path(&repo_root),
        };
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("create cache dir {}: {e}", parent.display()))?;
            }
        }
        let conn = Connection::open(&db_path)
            .map_err(|e| format!("open sqlite {}: {e}", db_path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(10))
            .map_err(|e| format!("set busy_timeout: {e}"))?;
        schema::init_schema(&conn).map_err(|e| format!("init schema: {e}"))?;
        Ok(Self {
            repo_root,
            db_path,
            conn,
        })
    }

    pub fn repo_root(&self) -> &Path {
        &self.repo_root
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Perform a full from-scratch extraction of the repository.
    pub fn extract(&mut self) -> Result<ExtractStats, String> {
        index::run_extract(&mut self.conn, &self.repo_root, &self.db_path, false)
    }

    /// Perform a fast incremental update, skipping unchanged files via mtime/size/sha256.
    pub fn update(&mut self) -> Result<ExtractStats, String> {
        index::run_extract(&mut self.conn, &self.repo_root, &self.db_path, true)
    }

    /// Ensure the index is populated and refreshed if empty or older than `max_age_ms`.
    pub fn ensure_fresh(&mut self, max_age_ms: u64) -> Result<Option<ExtractStats>, String> {
        let file_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
            .unwrap_or(0);
        if file_count == 0 {
            return self.extract().map(Some);
        }
        let last_ms: u64 = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'last_indexed_unix_ms'",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if now_ms.saturating_sub(last_ms) >= max_age_ms {
            return self.update().map(Some);
        }
        Ok(None)
    }

    /// Hybrid FTS5 + symbol + graph-centrality query.
    pub fn query(&self, text: &str, opts: &QueryOptions) -> Result<QueryReport, String> {
        query::run_query(&self.conn, text, opts)
    }

    /// Multi-hop cross-language reverse blast radius for a symbol, file path, or spec rule.
    pub fn affected(&self, target: &str, max_depth: usize) -> Result<AffectedReport, String> {
        impact::run_affected(&self.conn, target, max_depth)
    }

    /// Subsystem architecture rollup, boundaries, top hubs, and spec coverage.
    pub fn map(&self, subsystem: Option<&str>) -> Result<MapReport, String> {
        map::run_map(&self.conn, subsystem)
    }

    /// Look up one or more spec rules (`#r` definition + `r[impl]` + `r[verify]` sites).
    pub fn spec(&self, rule_query: &str) -> Result<SpecQueryReport, String> {
        map::run_spec(&self.conn, rule_query)
    }

    /// Repository-wide metrics and index statistics.
    pub fn stats(&self) -> Result<GraphStats, String> {
        map::run_stats(&self.conn, &self.db_path)
    }

    /// Render the live `.memex` repository architecture map into `out_path`.
    pub fn export_lit(&self, out_path: impl AsRef<Path>) -> Result<usize, String> {
        export_lit::export_code_map_lit(&self.conn, &self.db_path, out_path.as_ref())
    }

    /// Vector-space near-duplicate file mining + post-merge refactor manifest.
    pub fn dupes(
        &self,
        min_sim: f64,
        cross_lang_only: bool,
        limit: usize,
    ) -> Result<DupesReport, String> {
        analyze::run_dupes(&self.conn, min_sim, cross_lang_only, limit)
    }

    /// Subsystem drift outliers + god-file symbol-affinity split suggestions.
    pub fn drift(&self, limit: usize, god_loc: usize) -> Result<DriftReport, String> {
        analyze::run_drift(&self.conn, limit, god_loc)
    }

    /// Vector-space `r[impl]` / `r[verify]` candidates for uncovered spec rules.
    pub fn suggest_spec(
        &self,
        chapter_filter: Option<&str>,
        limit: usize,
    ) -> Result<SuggestSpecReport, String> {
        analyze::run_suggest_spec(&self.conn, chapter_filter, limit)
    }

    /// Load K-means vector-space clusters.
    pub fn clusters(&self) -> Vec<VectorCluster> {
        vectors::load_clusters(&self.conn)
    }

    /// Load top salient 2D PCA constellation points.
    pub fn constellation(&self, limit: usize) -> Vec<VectorPoint> {
        vectors::load_constellation_points(&self.conn, limit)
    }

    /// Import external dense vectors (e.g., EmbeddingGemma 2 / `sembed` JSONL) into `file_vecs`.
    pub fn import_vectors(&mut self, jsonl_path: impl AsRef<Path>) -> Result<usize, String> {
        vectors::import_external_vectors(&mut self.conn, jsonl_path.as_ref())
    }
}
