//! Multi-hop cross-language reverse blast-radius (`affected`) engine.

use crate::extract::walk::is_test_path;
use crate::types::{AffectedNode, AffectedReport};
use rusqlite::Connection;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

pub fn run_affected(
    conn: &Connection,
    target: &str,
    max_depth: usize,
) -> Result<AffectedReport, String> {
    let target = target.trim();
    let depth_limit = if max_depth == 0 { 3 } else { max_depth.min(6) };

    // Load file metadata for enrichment.
    let mut file_meta: HashMap<String, (String, String)> = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT path, lang, subsystem FROM files")
            .map_err(|e| format!("load file meta: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
                ))
            })
            .map_err(|e| format!("read file meta: {e}"))?;
        for (p, m) in rows.flatten() {
            file_meta.insert(p, m);
        }
    }

    // Build reverse impact adjacency list:
    // If X imports Y (`src=X -> dst=Y`), changing Y affects X (`Y -> X`).
    // If Mimas M generates TS G (`src=M -> dst=G, edge=tsgen`), changing M affects G (`M -> G`)!
    // If code/test F implements/verifies spec rule R (`src=F -> dst=R`), changing F affects R (`F -> R`) AND changing R affects F (`R -> F`)!
    // If spec rule C refines parent P (`src=C -> dst=P`), changing P affects C (`P -> C`).
    let mut impact_adj: HashMap<String, Vec<(String, String, String)>> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT src_type, src_id, dst_type, dst_id, edge_kind, file_path
                 FROM edges",
            )
            .map_err(|e| format!("load edges: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(|e| format!("read edges: {e}"))?;

        for row in rows.flatten() {
            let (src_type, src_id, dst_type, dst_id, edge_kind, file_path) = row;
            match edge_kind.as_str() {
                // Reverse dependency: changing dst impacts src.
                "imports" | "crate_dep" | "svelte_component" | "wikilink" => {
                    impact_adj.entry(dst_id.clone()).or_default().push((
                        src_type.clone(),
                        src_id.clone(),
                        edge_kind.clone(),
                    ));
                }
                // Forward codegen: changing `.mimas` (src) impacts generated `.gen.ts`/`.gen.svelte` (dst).
                "tsgen" => {
                    impact_adj.entry(src_id.clone()).or_default().push((
                        dst_type.clone(),
                        dst_id.clone(),
                        "tsgen".to_string(),
                    ));
                }
                // Bidirectional spec traceability:
                // - Changing code file impacts the spec rules it implements/verifies.
                // - Changing a spec rule impacts all implementing & verifying files.
                "spec_impl" | "spec_verify" => {
                    let code_node = if src_type == "file" {
                        src_id.clone()
                    } else {
                        file_path.clone()
                    };
                    impact_adj.entry(code_node.clone()).or_default().push((
                        "spec_rule".to_string(),
                        dst_id.clone(),
                        edge_kind.clone(),
                    ));
                    impact_adj.entry(dst_id.clone()).or_default().push((
                        "file".to_string(),
                        code_node,
                        edge_kind.clone(),
                    ));
                }
                // Spec hierarchy: changing parent rule impacts child rules.
                "spec_refines" | "spec_parts" => {
                    impact_adj.entry(dst_id.clone()).or_default().push((
                        "spec_rule".to_string(),
                        src_id.clone(),
                        edge_kind.clone(),
                    ));
                }
                _ => {}
            }
        }
    }

    // Resolve target into concrete seed nodes (exact file, path suffix, spec rule, or symbol name).
    let mut seeds: Vec<(String, String)> = Vec::new();
    let mut seen_seeds: HashSet<String> = HashSet::new();

    if file_meta.contains_key(target) {
        seen_seeds.insert(target.to_string());
        seeds.push(("file".to_string(), target.to_string()));
    } else {
        // Suffix file match (e.g., `a11y.mimas` or `agent-mcp/src/mcp.rs`).
        let suffix = format!("/{target}");
        for p in file_meta.keys() {
            if p == target || p.ends_with(&suffix) {
                if seen_seeds.insert(p.clone()) {
                    seeds.push(("file".to_string(), p.clone()));
                }
            }
        }
    }

    // Spec rule exact or prefix match.
    if let Ok(mut stmt) =
        conn.prepare("SELECT rule_id FROM spec_rules WHERE rule_id = ?1 OR rule_id LIKE ?2 LIMIT 20")
    {
        let pat = format!("{target}.%");
        if let Ok(rows) = stmt.query_map([target, pat.as_str()], |r| r.get::<_, String>(0)) {
            for rid in rows.flatten() {
                if seen_seeds.insert(rid.clone()) {
                    seeds.push(("spec_rule".to_string(), rid));
                }
            }
        }
    }

    // Symbol name match -> seed its defining files!
    if seeds.is_empty() {
        let sym_needle = target.rsplit("::").next().unwrap_or(target);
        if let Ok(mut stmt) = conn.prepare(
            "SELECT DISTINCT file_path FROM symbols WHERE name = ?1 COLLATE NOCASE LIMIT 15",
        ) {
            if let Ok(rows) = stmt.query_map([sym_needle], |r| r.get::<_, String>(0)) {
                for fp in rows.flatten() {
                    if seen_seeds.insert(fp.clone()) {
                        seeds.push(("file".to_string(), fp));
                    }
                }
            }
        }
    }

    // Multi-hop BFS from seeds.
    let mut visited: HashSet<String> = seeds.iter().map(|(_, id)| id.clone()).collect();
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    for (_, id) in &seeds {
        queue.push_back((id.clone(), 0));
    }

    let mut nodes: Vec<AffectedNode> = Vec::new();
    let mut subsystems: BTreeSet<String> = BTreeSet::new();
    let mut spec_rules: BTreeSet<String> = BTreeSet::new();
    let mut tsgen_bridges: BTreeSet<String> = BTreeSet::new();

    while let Some((curr, depth)) = queue.pop_front() {
        if depth >= depth_limit {
            continue;
        }
        let Some(neighbors) = impact_adj.get(&curr) else {
            continue;
        };
        for (ntype, nid, edge_kind) in neighbors {
            if edge_kind == "tsgen" {
                tsgen_bridges.insert(format!("{curr} -> {nid}"));
            }
            if !visited.insert(nid.clone()) {
                continue;
            }
            let next_depth = depth + 1;
            let (lang, subsystem, file_path) = if ntype == "spec_rule" {
                spec_rules.insert(nid.clone());
                let spec_file = conn
                    .query_row(
                        "SELECT file_path FROM spec_rules WHERE rule_id = ?1",
                        [nid],
                        |r| r.get::<_, String>(0),
                    )
                    .unwrap_or_else(|_| "spec".to_string());
                ("typst".to_string(), "spec".to_string(), spec_file)
            } else if let Some((l, sub)) = file_meta.get(nid) {
                subsystems.insert(sub.clone());
                (l.clone(), sub.clone(), nid.clone())
            } else {
                ("unknown".to_string(), "external".to_string(), nid.clone())
            };

            let is_test = ntype == "file" && is_test_path(nid);
            nodes.push(AffectedNode {
                node_type: ntype.clone(),
                id: nid.clone(),
                file_path,
                lang,
                subsystem,
                depth: next_depth,
                via_edge: edge_kind.clone(),
                via_source: curr.clone(),
                is_test,
            });
            queue.push_back((nid.clone(), next_depth));
        }
    }

    nodes.sort_by(|a, b| {
        a.depth
            .cmp(&b.depth)
            .then_with(|| a.node_type.cmp(&b.node_type))
            .then_with(|| a.id.cmp(&b.id))
    });

    let affected_files = nodes.iter().filter(|n| n.node_type == "file").count();
    let affected_tests = nodes.iter().filter(|n| n.is_test).count();

    Ok(AffectedReport {
        target: target.to_string(),
        max_depth: depth_limit,
        seeds: seeds.into_iter().map(|(_, id)| id).collect(),
        total_affected: nodes.len(),
        affected_files,
        affected_tests,
        affected_subsystems: subsystems.into_iter().collect(),
        affected_spec_rules: spec_rules.into_iter().collect(),
        tsgen_bridges: tsgen_bridges.into_iter().collect(),
        nodes,
    })
}
