//! `nina-map` — CLI for the Nina-native code knowledge graph, hybrid search, blast radius,
//! architecture map, spec traceability, and live `.memex` export.

use literate_code_graph::types::QueryOptions;
use literate_code_graph::{find_repo_root, CodeGraph};
use std::path::PathBuf;

const USAGE: &str = r#"nina-map — Nina-native code knowledge graph, hybrid search & live repo map

USAGE:
  nina-map extract [--repo PATH] [--db PATH] [--json]
  nina-map update  [--repo PATH] [--db PATH] [--json]
  nina-map query "<text>" [--lang L] [--subsystem S] [--limit N] [--repo PATH] [--db PATH] [--json]
  nina-map affected <symbol-or-path-or-rule> [--depth N] [--repo PATH] [--db PATH] [--json]
  nina-map map [subsystem] [--repo PATH] [--db PATH] [--json]
  nina-map spec <rule-id> [--repo PATH] [--db PATH] [--json]
  nina-map stats [--repo PATH] [--db PATH] [--json]
  nina-map dupes [--min-sim F] [--cross-lang] [--limit N] [--repo PATH] [--db PATH] [--json]
  nina-map drift [--god-loc N] [--limit N] [--repo PATH] [--db PATH] [--json]
  nina-map suggest-spec [--chapter C] [--limit N] [--repo PATH] [--db PATH] [--json]
  nina-map import-vectors <jsonl-path> [--repo PATH] [--db PATH] [--json]
  nina-map export-lit [--out PATH] [--repo PATH] [--db PATH] [--json]
"#;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{USAGE}");
        return;
    }
    if let Err(err) = dispatch(&args) {
        eprintln!("nina-map error: {err}");
        std::process::exit(1);
    }
}

fn dispatch(args: &[String]) -> Result<(), String> {
    let cmd = args[0].as_str();
    let rest = &args[1..];

    let mut repo_arg: Option<PathBuf> = None;
    let mut db_arg: Option<PathBuf> = None;
    let mut out_arg: Option<PathBuf> = None;
    let mut lang: Option<String> = None;
    let mut subsystem: Option<String> = None;
    let mut chapter: Option<String> = None;
    let mut limit: usize = 15;
    let mut depth: usize = 3;
    let mut min_sim: f64 = 0.80;
    let mut god_loc: usize = 2500;
    let mut cross_lang = false;
    let mut as_json = false;
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--repo" => {
                i += 1;
                repo_arg = Some(PathBuf::from(
                    rest.get(i).ok_or("--repo requires a path")?,
                ));
            }
            "--db" => {
                i += 1;
                db_arg = Some(PathBuf::from(rest.get(i).ok_or("--db requires a path")?));
            }
            "--out" => {
                i += 1;
                out_arg = Some(PathBuf::from(rest.get(i).ok_or("--out requires a path")?));
            }
            "--lang" => {
                i += 1;
                lang = Some(rest.get(i).ok_or("--lang requires a value")?.clone());
            }
            "--subsystem" => {
                i += 1;
                subsystem = Some(rest.get(i).ok_or("--subsystem requires a value")?.clone());
            }
            "--limit" => {
                i += 1;
                limit = rest
                    .get(i)
                    .ok_or("--limit requires a number")?
                    .parse()
                    .map_err(|_| "--limit must be a positive integer")?;
            }
            "--depth" => {
                i += 1;
                depth = rest
                    .get(i)
                    .ok_or("--depth requires a number")?
                    .parse()
                    .map_err(|_| "--depth must be a positive integer")?;
            }
            "--min-sim" => {
                i += 1;
                min_sim = rest
                    .get(i)
                    .ok_or("--min-sim requires a float")?
                    .parse()
                    .map_err(|_| "--min-sim must be a float between 0.5 and 0.99")?;
            }
            "--god-loc" => {
                i += 1;
                god_loc = rest
                    .get(i)
                    .ok_or("--god-loc requires an integer")?
                    .parse()
                    .map_err(|_| "--god-loc must be a positive integer")?;
            }
            "--chapter" => {
                i += 1;
                chapter = Some(rest.get(i).ok_or("--chapter requires a value")?.clone());
            }
            "--cross-lang" => cross_lang = true,
            "--json" => as_json = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown flag: {other}"));
            }
            pos => positionals.push(pos.to_string()),
        }
        i += 1;
    }

    let repo_root = match repo_arg {
        Some(p) => p,
        None => find_repo_root(&std::env::current_dir().map_err(|e| e.to_string())?),
    };

    let mut graph = CodeGraph::open(&repo_root, db_arg.as_deref())?;

    match cmd {
        "extract" => {
            let st = graph.extract()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "Extracted {} files ({} LOC, {} symbols, {} edges, {} spec rules, {} cargo crates) in {} ms -> {}",
                    st.total_files,
                    st.total_loc,
                    st.total_symbols,
                    st.total_edges,
                    st.total_spec_rules,
                    st.cargo_crates,
                    st.elapsed_ms,
                    st.db_path
                );
            }
        }
        "update" => {
            let st = graph.update()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "Updated {} files (indexed {}, skipped {}, removed {}) in {} ms -> total {} symbols, {} edges",
                    st.scanned_files,
                    st.indexed_files,
                    st.skipped_files,
                    st.removed_files,
                    st.elapsed_ms,
                    st.total_symbols,
                    st.total_edges
                );
            }
        }
        "query" => {
            let q = positionals.join(" ");
            if q.trim().is_empty() {
                return Err("query requires search text".to_string());
            }
            let _ = graph.ensure_fresh(u64::MAX)?;
            let opts = QueryOptions {
                lang,
                subsystem,
                limit,
            };
            let rep = graph.query(&q, &opts)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Query {:?}: {} matches (showing {})",
                    rep.query,
                    rep.total_hits,
                    rep.hits.len()
                );
                for h in &rep.hits {
                    let vtag = h
                        .vector_score
                        .map(|v| format!(" vec:{v:.2}"))
                        .unwrap_or_default();
                    println!(
                        "  [{:.1}{}] {}:{}  {} {} ({}, {})",
                        h.score, vtag, h.file_path, h.line, h.kind, h.name, h.lang, h.subsystem
                    );
                    if !h.signature.is_empty() {
                        println!("        {}", h.signature);
                    }
                    if !h.doc.is_empty() {
                        println!("        doc: {}", h.doc);
                    }
                    if let Some(src) = &h.tsgen_source {
                        println!("        tsgen <- {src}");
                    }
                    if !h.tsgen_outputs.is_empty() {
                        println!("        tsgen -> {}", h.tsgen_outputs.join(", "));
                    }
                    if !h.callers.is_empty() {
                        let list: Vec<String> = h
                            .callers
                            .iter()
                            .take(4)
                            .map(|c| format!("{}({})", c.target, c.kind))
                            .collect();
                        println!("        in:  {}", list.join(", "));
                    }
                    if !h.spec_rules.is_empty() {
                        println!("        spec: {}", h.spec_rules.join(", "));
                    }
                }
            }
        }
        "affected" => {
            let target = positionals
                .first()
                .ok_or("affected requires a symbol, path, or spec rule")?;
            let _ = graph.ensure_fresh(u64::MAX)?;
            let rep = graph.affected(target, depth)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Affected by {:?} (depth {}, seeds: {}): {} nodes ({} files, {} tests, {} spec rules, {} subsystems)",
                    rep.target,
                    rep.max_depth,
                    rep.seeds.join(", "),
                    rep.total_affected,
                    rep.affected_files,
                    rep.affected_tests,
                    rep.affected_spec_rules.len(),
                    rep.affected_subsystems.len()
                );
                if !rep.tsgen_bridges.is_empty() {
                    println!("  tsgen bridges: {}", rep.tsgen_bridges.join(" | "));
                }
                for n in rep.nodes.iter().take(40) {
                    let test_tag = if n.is_test { " [TEST]" } else { "" };
                    println!(
                        "  d{} [{}] {} ({}, {}) via {} <- {}{}",
                        n.depth, n.node_type, n.id, n.lang, n.subsystem, n.via_edge, n.via_source, test_tag
                    );
                }
                if rep.nodes.len() > 40 {
                    println!("  ... and {} more (use --json for full list)", rep.nodes.len() - 40);
                }
            }
        }
        "map" => {
            let sub_arg = positionals.first().map(String::as_str).or(subsystem.as_deref());
            let _ = graph.ensure_fresh(u64::MAX)?;
            let rep = graph.map(sub_arg)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Architecture Map [{}]: {} files ({} corpus quarantined), {} LOC, {} symbols, {} edges, {} spec rules (direct impl {:.1}% / verify {:.1}%, effective {:.1}% / {:.1}%)",
                    rep.scope,
                    rep.total_files,
                    rep.corpus_files,
                    rep.total_loc,
                    rep.total_symbols,
                    rep.total_edges,
                    rep.total_spec_rules,
                    rep.spec_impl_pct,
                    rep.spec_verify_pct,
                    rep.spec_effective_impl_pct,
                    rep.spec_effective_verify_pct
                );
                println!("\nSubsystems (top 20 by LOC):");
                for s in rep.subsystems.iter().take(20) {
                    println!(
                        "  {:<22} {:<7} {:>5} files {:>8} LOC {:>6} syms  in:{:<4} out:{:<4} spec:{}/{}",
                        s.subsystem,
                        s.primary_lang,
                        s.files,
                        s.loc,
                        s.symbols,
                        s.in_edges,
                        s.out_edges,
                        s.spec_impls,
                        s.spec_verifies
                    );
                }
                println!("\nCross-Language Boundaries:");
                for b in &rep.boundaries {
                    println!("  {:<34} {:>6} ({})", b.boundary, b.count, b.edge_kind);
                }
                println!("\nTop Blast-Radius Hubs:");
                for h in rep.top_hubs.iter().take(12) {
                    println!(
                        "  in:{:<4} out:{:<4} {:<6} {}",
                        h.in_degree, h.out_degree, h.lang, h.file_path
                    );
                }
            }
        }
        "spec" => {
            let rule_id = positionals
                .first()
                .ok_or("spec requires a rule-id or prefix")?;
            let _ = graph.ensure_fresh(u64::MAX)?;
            let rep = graph.spec(rule_id)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("Spec query {:?}: {} rule(s)", rep.query, rep.rules.len());
                for r in &rep.rules {
                    let def = match (&r.defined_in, r.line) {
                        (Some(f), Some(l)) => format!("{f}:{l}"),
                        _ => "(undefined)".to_string(),
                    };
                    println!(
                        "  {} [{}] \"{}\" — {} (chapter {})",
                        r.rule_id, r.level, r.title, def, r.chapter
                    );
                    if !r.refines.is_empty() {
                        println!("    refines: {}", r.refines.join(", "));
                    }
                    for s in &r.impl_sites {
                        println!("    r[impl]   {}:{} ({})", s.file_path, s.line, s.lang);
                    }
                    for s in &r.verify_sites {
                        println!("    r[verify] {}:{} ({})", s.file_path, s.line, s.lang);
                    }
                }
            }
        }
        "stats" => {
            let _ = graph.ensure_fresh(u64::MAX)?;
            let st = graph.stats()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "Code Graph Stats ({} — {:.2} MiB):",
                    st.db_path,
                    st.db_bytes as f64 / (1024.0 * 1024.0)
                );
                println!(
                    "  files: {} ({} corpus quarantined / {} LOC), LOC: {}, symbols: {}, edges: {}, vectors: {} ({}d), last_extract: {} ms",
                    st.files, st.corpus_files, st.corpus_loc, st.loc, st.symbols, st.edges, st.vector_files, st.vector_dim, st.last_extract_ms
                );
                println!(
                    "  spec rules: {} (direct impl: {} / {:.1}%, verify: {} / {:.1}% | transitive impl: {} / {:.1}%, verify: {} / {:.1}%)",
                    st.spec_rules,
                    st.spec_impl_covered,
                    st.spec_impl_pct,
                    st.spec_verify_covered,
                    st.spec_verify_pct,
                    st.spec_effective_impl_covered,
                    st.spec_effective_impl_pct,
                    st.spec_effective_verify_covered,
                    st.spec_effective_verify_pct
                );
                println!("  by lang: {:?}", st.files_by_lang);
                println!("  edges by kind: {:?}", st.edges_by_kind);
            }
        }
        "dupes" => {
            let _ = graph.ensure_fresh(u64::MAX)?;
            let rep = graph.dupes(min_sim, cross_lang, limit)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Vector Near-Duplicates (min_sim {:.2}, scanned {} files): {} pairs (showing {})",
                    rep.min_similarity,
                    rep.scanned_files,
                    rep.total_pairs,
                    rep.pairs.len()
                );
                for p in &rep.pairs {
                    println!(
                        "  [{:.3}] {} ({}, {} LOC) <-> {} ({}, {} LOC) [{}]",
                        p.similarity, p.file_a, p.lang_a, p.loc_a, p.file_b, p.lang_b, p.loc_b, p.kind
                    );
                }
                let m = &rep.manifest;
                println!(
                    "\nPost-Merge Refactor Manifest: {} web/src shims, {} .gen.* files, {} quarantined corpus files ({} LOC)",
                    m.ts_shim_files, m.tsgen_files, m.corpus_files, m.corpus_loc
                );
                for s in m.repeated_extern_stubs.iter().take(8) {
                    println!("  stub {:<20} ({}) repeated in {} files", s.name, s.kind, s.file_count);
                }
            }
        }
        "drift" => {
            let _ = graph.ensure_fresh(u64::MAX)?;
            let rep = graph.drift(limit, god_loc)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Architectural Drift ({} subsystems scanned): {} outliers, {} god-file split proposals",
                    rep.scanned_subsystems,
                    rep.outliers.len(),
                    rep.god_file_splits.len()
                );
                for o in &rep.outliers {
                    println!(
                        "  [+{:.3}] {} ({} LOC): {} ({:.2}) -> {} ({:.2})",
                        o.margin,
                        o.file_path,
                        o.loc,
                        o.current_subsystem,
                        o.own_similarity,
                        o.suggested_subsystem,
                        o.suggested_similarity
                    );
                }
                println!("\nGod-File Split Proposals:");
                for g in &rep.god_file_splits {
                    println!(
                        "  {} ({} LOC, {} syms, in:{} out:{})",
                        g.file_path, g.loc, g.symbol_count, g.in_degree, g.out_degree
                    );
                    for sm in &g.suggested_modules {
                        println!(
                            "    - module `{}` ({} syms): {}",
                            sm.module_hint,
                            sm.symbol_count,
                            sm.sample_symbols.join(", ")
                        );
                    }
                }
            }
        }
        "suggest-spec" => {
            let ch = chapter.as_deref().or_else(|| positionals.first().map(String::as_str));
            let _ = graph.ensure_fresh(u64::MAX)?;
            let rep = graph.suggest_spec(ch, limit)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Spec Gap Suggestions (filter: {:?}): {} uncovered rules (showing {})",
                    rep.chapter_filter,
                    rep.total_uncovered,
                    rep.suggestions.len()
                );
                for s in &rep.suggestions {
                    println!(
                        "  {} [{}] \"{}\" (missing: {})",
                        s.rule_id, s.level, s.title, s.missing
                    );
                    for c in &s.impl_candidates {
                        println!("    r[impl]?   [{:.2}] {} ({})", c.similarity, c.file_path, c.lang);
                    }
                    for c in &s.verify_candidates {
                        println!("    r[verify]? [{:.2}] {} ({})", c.similarity, c.file_path, c.lang);
                    }
                }
            }
        }
        "import-vectors" => {
            let path = positionals
                .first()
                .ok_or("import-vectors requires a JSONL file path")?;
            let count = graph.import_vectors(path)?;
            if as_json {
                println!("{}", serde_json::json!({"ok": true, "imported": count}));
            } else {
                println!("Imported {} external vectors from {}", count, path);
            }
        }
        "export-lit" => {
            let _ = graph.ensure_fresh(u64::MAX)?;
            let out_path = out_arg.unwrap_or_else(|| {
                graph
                    .repo_root()
                    .join("host/web/lessons/code-map.memex")
            });
            let bytes = graph.export_lit(&out_path)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::json!({
                        "ok": true,
                        "out": out_path.to_string_lossy(),
                        "bytes": bytes
                    })
                );
            } else {
                println!("Exported {} bytes -> {}", bytes, out_path.display());
            }
        }
        other => {
            return Err(format!("unknown subcommand: {other}\n\n{USAGE}"));
        }
    }
    Ok(())
}
