//! Local code knowledge graph MCP tools (`memex_code_search`, `memex_code_affected`, `memex_code_map`).
//!
//! Backed by `literate-code-graph`'s persistent SQLite FTS5 + cross-language graph database.
//! Works with or without a connected browser tab, auto-updating incrementally when stale.

use literate_code_graph::types::QueryOptions;
use literate_code_graph::{find_repo_root, CodeGraph};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Freshness window before running an incremental `update` on disk (ms).
const DEFAULT_STALE_MS: u64 = 2_000;

/// Tool names handled locally by this module before browser `route()`.
pub const CODE_GRAPH_TOOLS: &[&str] = &[
    "memex_code_search",
    "memex_code_affected",
    "memex_code_map",
    "memex_code_dupes",
    "memex_code_drift",
    "memex_code_suggest_spec",
];

fn resolve_repo(args: &Value) -> PathBuf {
    if let Some(p) = args
        .get("repo")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return PathBuf::from(p);
    }
    if let Ok(env_repo) = std::env::var("NINA_CODE_GRAPH_REPO") {
        if !env_repo.is_empty() {
            return PathBuf::from(env_repo);
        }
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    find_repo_root(&cwd)
}

fn resolve_db(args: &Value) -> Option<PathBuf> {
    if let Some(p) = args
        .get("db")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return Some(PathBuf::from(p));
    }
    std::env::var("NINA_CODE_GRAPH_DB")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn run_sync(name: &str, args: &Value) -> Result<Value, String> {
    let repo = resolve_repo(args);
    let db = resolve_db(args);
    let stale_ms = if args.get("refresh").and_then(Value::as_bool).unwrap_or(false) {
        0
    } else {
        DEFAULT_STALE_MS
    };

    let mut graph = CodeGraph::open(&repo, db.as_deref())?;
    let refreshed = graph.ensure_fresh(stale_ms)?;

    match name {
        "memex_code_search" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "memex_code_search requires a non-empty `query` string".to_string())?;
            let lang = args
                .get("lang")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let subsystem = args
                .get("subsystem")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).clamp(1, 30))
                .unwrap_or(10);

            let report = graph.query(
                query,
                &QueryOptions {
                    lang,
                    subsystem,
                    limit,
                },
            )?;
            Ok(json!({
                "query": report.query,
                "total_hits": report.total_hits,
                "refreshed": refreshed.as_ref().map(|r| json!({
                    "mode": r.mode,
                    "indexed": r.indexed_files,
                    "elapsed_ms": r.elapsed_ms,
                })),
                "hits": report.hits,
            }))
        }
        "memex_code_affected" => {
            let target = args
                .get("target")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "memex_code_affected requires a non-empty `target` (symbol, file path, or spec rule)"
                        .to_string()
                })?;
            let depth = args
                .get("depth")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).clamp(1, 6))
                .unwrap_or(3);

            let mut report = graph.affected(target, depth)?;
            let truncated = report.nodes.len() > 50;
            report.nodes.truncate(50);
            Ok(json!({
                "target": report.target,
                "max_depth": report.max_depth,
                "seeds": report.seeds,
                "total_affected": report.total_affected,
                "affected_files": report.affected_files,
                "affected_tests": report.affected_tests,
                "affected_subsystems": report.affected_subsystems,
                "affected_spec_rules": report.affected_spec_rules,
                "tsgen_bridges": report.tsgen_bridges,
                "truncated": truncated,
                "nodes": report.nodes,
            }))
        }
        "memex_code_map" => {
            let subsystem = args
                .get("subsystem")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let mut report = graph.map(subsystem)?;
            report.subsystems.truncate(20);
            report.top_hubs.truncate(12);
            report.cross_links.truncate(15);
            report.spec_chapters.truncate(15);
            Ok(json!({
                "scope": report.scope,
                "total_files": report.total_files,
                "total_loc": report.total_loc,
                "corpus_files": report.corpus_files,
                "corpus_loc": report.corpus_loc,
                "total_symbols": report.total_symbols,
                "total_edges": report.total_edges,
                "total_spec_rules": report.total_spec_rules,
                "spec_impl_pct": report.spec_impl_pct,
                "spec_verify_pct": report.spec_verify_pct,
                "spec_effective_impl_pct": report.spec_effective_impl_pct,
                "spec_effective_verify_pct": report.spec_effective_verify_pct,
                "subsystems": report.subsystems,
                "boundaries": report.boundaries,
                "top_hubs": report.top_hubs,
                "cross_links": report.cross_links,
                "spec_chapters": report.spec_chapters,
            }))
        }
        "memex_code_dupes" => {
            let min_sim = args
                .get("min_sim")
                .and_then(Value::as_f64)
                .unwrap_or(0.80)
                .clamp(0.5, 0.99);
            let cross_lang = args
                .get("cross_lang")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).clamp(1, 50))
                .unwrap_or(20);
            let report = graph.dupes(min_sim, cross_lang, limit)?;
            serde_json::to_value(report).map_err(|e| format!("serialize dupes: {e}"))
        }
        "memex_code_drift" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).clamp(1, 40))
                .unwrap_or(15);
            let god_loc = args
                .get("god_loc")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).clamp(300, 50_000))
                .unwrap_or(2500);
            let report = graph.drift(limit, god_loc)?;
            serde_json::to_value(report).map_err(|e| format!("serialize drift: {e}"))
        }
        "memex_code_suggest_spec" => {
            let chapter = args
                .get("chapter")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).clamp(1, 40))
                .unwrap_or(15);
            let report = graph.suggest_spec(chapter, limit)?;
            serde_json::to_value(report).map_err(|e| format!("serialize suggest_spec: {e}"))
        }
        other => Err(format!("unknown code graph tool: {other}")),
    }
}

/// Dispatch one of the local code-graph MCP tools off the Tokio runtime.
/// Returns `None` if `name` is not a code-graph tool.
pub async fn maybe_call(name: &str, args: &Value) -> Option<Result<Value, String>> {
    if !CODE_GRAPH_TOOLS.contains(&name) {
        return None;
    }
    let name_owned = name.to_string();
    let args_owned = args.clone();
    let res = tokio::task::spawn_blocking(move || run_sync(&name_owned, &args_owned))
        .await
        .map_err(|e| format!("code graph worker panicked: {e}"))
        .and_then(|r| r);
    Some(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    fn temp_fixture() -> (PathBuf, PathBuf) {
        let id = N.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("agent-mcp-cg-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("host/web/memex")).unwrap();
        fs::create_dir_all(root.join("host/web/src")).unwrap();
        fs::create_dir_all(root.join("spec/chapters")).unwrap();

        fs::write(
            root.join("spec/chapters/01-sync.typ"),
            r#"#chapter("sync", 0)
#r("sync.frontier", title: "Frontier exchange", level: "must")[
  Peers exchange frontiers.
]
"#,
        )
        .unwrap();

        fs::write(
            root.join("host/web/memex/sync_state.lina"),
            r#"// Sync frontier state helper.
// r[impl sync.frontier]
pub fn merge_frontier(a: int, b: int) -> int { a + b }
"#,
        )
        .unwrap();

        fs::write(
            root.join("host/web/src/sync_state.gen.ts"),
            r#"// Generated by tsgen (host/tsgen) from host/web/memex/sync_state.lina. Do not edit this file.
export function mergeFrontier(a: number, b: number): number { return a + b; }
"#,
        )
        .unwrap();

        fs::write(
            root.join("host/web/src/App.svelte"),
            r#"<script lang="ts">
import { mergeFrontier } from './sync_state.gen';
export const merged = () => mergeFrontier(1, 2);
</script>
<div>{merged()}</div>
"#,
        )
        .unwrap();

        let db = root.join("cg.sqlite");
        (root, db)
    }

    #[tokio::test]
    async fn mcp_code_graph_tools_search_affected_map_and_auto_update() {
        let (root, db) = temp_fixture();
        let repo_s = root.to_string_lossy().to_string();
        let db_s = db.to_string_lossy().to_string();

        // 1. memex_code_search builds the index automatically on first call.
        let search_res = maybe_call(
            "memex_code_search",
            &json!({"query": "mergeFrontier", "repo": repo_s, "db": db_s, "limit": 5}),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(search_res["total_hits"].as_u64().unwrap() >= 1);
        assert_eq!(search_res["hits"][0]["file_path"], "host/web/src/sync_state.gen.ts");
        assert_eq!(
            search_res["hits"][0]["tsgen_source"],
            "host/web/memex/sync_state.lina"
        );

        // 2. memex_code_affected traces cross-language Mimas -> tsgen -> TS -> Svelte + Spec.
        let aff_res = maybe_call(
            "memex_code_affected",
            &json!({"target": "host/web/memex/sync_state.lina", "depth": 3, "repo": repo_s, "db": db_s}),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(aff_res["total_affected"].as_u64().unwrap() >= 3);
        let node_ids: Vec<&str> = aff_res["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|n| n["id"].as_str())
            .collect();
        assert!(node_ids.contains(&"host/web/src/sync_state.gen.ts"));
        assert!(node_ids.contains(&"host/web/src/App.svelte"));
        assert!(node_ids.contains(&"sync.frontier"));

        // 3. memex_code_map rolls up subsystems, boundaries, and spec coverage.
        let map_res = maybe_call(
            "memex_code_map",
            &json!({"repo": repo_s, "db": db_s}),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(map_res["total_files"], 4);
        assert_eq!(map_res["total_spec_rules"], 1);
        assert_eq!(map_res["spec_impl_pct"], 100.0);

        // 4. Vector-space tools: dupes, drift, suggest_spec.
        let dupes_res = maybe_call(
            "memex_code_dupes",
            &json!({"min_sim": 0.75, "repo": repo_s, "db": db_s}),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(dupes_res["manifest"].is_object());

        let drift_res = maybe_call(
            "memex_code_drift",
            &json!({"repo": repo_s, "db": db_s}),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(drift_res["outliers"].is_array());

        let spec_sug = maybe_call(
            "memex_code_suggest_spec",
            &json!({"repo": repo_s, "db": db_s}),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(spec_sug["suggestions"].is_array());

        // 5. Incremental refresh picks up newly added symbols.
        fs::write(
            root.join("host/web/memex/sync_state.lina"),
            "// r[impl sync.frontier]\npub fn fresh_mcp_symbol() -> int { 7 }\n",
        )
        .unwrap();
        let fresh_res = maybe_call(
            "memex_code_search",
            &json!({"query": "fresh_mcp_symbol", "repo": repo_s, "db": db_s, "refresh": true}),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(fresh_res["hits"][0]["name"], "fresh_mcp_symbol");

        let _ = fs::remove_dir_all(&root);
    }
}
