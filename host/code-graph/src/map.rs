//! Architecture rollup (`map`), spec rule trace (`spec`), and repo-wide metrics (`stats`).

use crate::types::{
    BoundaryMetric, GraphStats, HubItem, MapReport, SpecChapterCoverage, SpecQueryReport,
    SpecRuleDetail, SpecSite, SubsystemLink, SubsystemSummary,
};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

pub fn run_map(conn: &Connection, subsystem_filter: Option<&str>) -> Result<MapReport, String> {
    let scope = subsystem_filter.unwrap_or("repo").to_string();

    // Load file info (quarantining `is_corpus = 1` files from top hubs and reporting them separately).
    let mut file_sub: HashMap<String, (String, String, usize, bool)> = HashMap::new();
    let mut sub_agg: BTreeMap<String, SubsystemSummary> = BTreeMap::new();
    let mut corpus_files = 0usize;
    let mut corpus_loc = 0usize;
    {
        let mut stmt = conn
            .prepare("SELECT path, lang, subsystem, loc, is_corpus FROM files")
            .map_err(|e| format!("read files: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? as usize,
                    r.get::<_, i64>(4)? != 0,
                ))
            })
            .map_err(|e| format!("map files: {e}"))?;
        for (path, lang, sub, loc, is_corpus) in rows.flatten() {
            file_sub.insert(path.clone(), (sub.clone(), lang.clone(), loc, is_corpus));
            if is_corpus {
                corpus_files += 1;
                corpus_loc += loc;
            }
            if let Some(f) = subsystem_filter {
                if sub != f && !sub.starts_with(&format!("{f}/")) {
                    continue;
                }
            }
            let entry = sub_agg.entry(sub.clone()).or_insert_with(|| SubsystemSummary {
                subsystem: sub.clone(),
                files: 0,
                loc: 0,
                symbols: 0,
                primary_lang: String::new(),
                languages: BTreeMap::new(),
                in_edges: 0,
                out_edges: 0,
                spec_impls: 0,
                spec_verifies: 0,
            });
            entry.files += 1;
            entry.loc += loc;
            *entry.languages.entry(lang).or_insert(0) += 1;
        }
    }

    // Count symbols per subsystem.
    {
        let mut stmt = conn
            .prepare(
                "SELECT f.subsystem, COUNT(*)
                 FROM symbols s
                 JOIN files f ON f.path = s.file_path
                 GROUP BY f.subsystem",
            )
            .map_err(|e| format!("count symbols: {e}"))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))
            .map_err(|e| format!("read symbol counts: {e}"))?;
        for (sub, cnt) in rows.flatten() {
            if let Some(entry) = sub_agg.get_mut(&sub) {
                entry.symbols = cnt;
            }
        }
    }

    // Compute primary language for each subsystem.
    for entry in sub_agg.values_mut() {
        entry.primary_lang = entry
            .languages
            .iter()
            .max_by_key(|(_, v)| *v)
            .map(|(k, _)| k.clone())
            .unwrap_or_else(|| "other".to_string());
    }

    // Walk edges for cross-subsystem links, file degrees, boundary metrics, and spec counts.
    let mut cross_counts: HashMap<(String, String, String), usize> = HashMap::new();
    let mut in_deg: HashMap<String, usize> = HashMap::new();
    let mut out_deg: HashMap<String, usize> = HashMap::new();
    let mut boundary_counts: HashMap<(&'static str, &'static str, &'static str, &'static str), usize> =
        HashMap::new();

    {
        let mut stmt = conn
            .prepare("SELECT src_type, src_id, dst_type, dst_id, edge_kind, file_path FROM edges")
            .map_err(|e| format!("read edges: {e}"))?;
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
            .map_err(|e| format!("map edges: {e}"))?;
        for (src_type, src_id, dst_type, dst_id, edge_kind, file_path) in rows.flatten() {
            if src_type == "file" {
                *out_deg.entry(src_id.clone()).or_insert(0) += 1;
            }
            if dst_type == "file" {
                *in_deg.entry(dst_id.clone()).or_insert(0) += 1;
            }

            if edge_kind == "spec_impl" || edge_kind == "spec_verify" {
                if let Some((sub, _, _, _)) = file_sub.get(&file_path) {
                    if let Some(entry) = sub_agg.get_mut(sub) {
                        if edge_kind == "spec_impl" {
                            entry.spec_impls += 1;
                        } else {
                            entry.spec_verifies += 1;
                        }
                    }
                }
                let key = if edge_kind == "spec_impl" {
                    ("Code -> Spec (r[impl])", "spec_impl", "rust/ts/mimas", "typst/lit")
                } else {
                    ("Tests/E2E -> Spec (r[verify])", "spec_verify", "rust/js/ts/mimas", "typst/lit")
                };
                *boundary_counts.entry(key).or_insert(0) += 1;
                continue;
            }

            if edge_kind == "tsgen" {
                *boundary_counts
                    .entry(("Mimas -> tsgen -> TS/Svelte", "tsgen", "mimas", "ts/svelte"))
                    .or_insert(0) += 1;
            } else if edge_kind == "crate_dep" {
                *boundary_counts
                    .entry(("Rust Cargo Crates", "crate_dep", "rust", "rust"))
                    .or_insert(0) += 1;
            } else if edge_kind == "wikilink" {
                *boundary_counts
                    .entry(("Nina Page Wikilinks", "wikilink", "lit", "lit/mimas"))
                    .or_insert(0) += 1;
            } else if edge_kind == "mimas_binding" {
                *boundary_counts
                    .entry(("Typst #m.* -> Mimas Bindings", "mimas_binding", "lit", "mimas"))
                    .or_insert(0) += 1;
            } else if edge_kind == "svelte_component" {
                *boundary_counts
                    .entry(("Svelte Component Composition", "svelte_component", "svelte", "svelte"))
                    .or_insert(0) += 1;
            }

            if src_type == "file" && dst_type == "file" {
                if let (Some((s_sub, s_lang, _, _)), Some((d_sub, d_lang, _, _))) =
                    (file_sub.get(&src_id), file_sub.get(&dst_id))
                {
                    if s_lang != d_lang && edge_kind == "imports" {
                        if (s_lang == "ts" || s_lang == "js" || s_lang == "svelte") && d_lang == "rust" {
                            *boundary_counts
                                .entry(("Web TS/Svelte -> Rust WASM", "imports", "ts/svelte/js", "rust"))
                                .or_insert(0) += 1;
                        } else if (s_lang == "ts" || s_lang == "svelte") && (d_lang == "memex" || d_lang == "lina" || d_lang == "lit" || d_lang == "mimas") {
                            *boundary_counts
                                .entry(("Web TS -> Nina Pages/Kits", "imports", "ts/svelte", "lit/mimas"))
                                .or_insert(0) += 1;
                        } else if (s_lang == "memex" || s_lang == "lit") && (d_lang == "lina" || d_lang == "mimas") {
                            *boundary_counts
                                .entry(("Nina .memex -> Mimas Kits", "imports", "lit", "mimas"))
                                .or_insert(0) += 1;
                        }
                    }
                    if s_sub != d_sub {
                        if let Some(e) = sub_agg.get_mut(s_sub) {
                            e.out_edges += 1;
                        }
                        if let Some(e) = sub_agg.get_mut(d_sub) {
                            e.in_edges += 1;
                        }
                        let include_link = match subsystem_filter {
                            None => true,
                            Some(f) => {
                                s_sub == f
                                    || d_sub == f
                                    || s_sub.starts_with(&format!("{f}/"))
                                    || d_sub.starts_with(&format!("{f}/"))
                            }
                        };
                        if include_link {
                            *cross_counts
                                .entry((s_sub.clone(), d_sub.clone(), edge_kind))
                                .or_insert(0) += 1;
                        }
                    }
                }
            }
        }
    }

    let mut subsystems: Vec<SubsystemSummary> = sub_agg.into_values().collect();
    subsystems.sort_by(|a, b| b.loc.cmp(&a.loc).then_with(|| a.subsystem.cmp(&b.subsystem)));

    let mut cross_links: Vec<SubsystemLink> = cross_counts
        .into_iter()
        .map(|((from, to, edge_kind), edges)| SubsystemLink {
            from,
            to,
            edges,
            edge_kind,
        })
        .collect();
    cross_links.sort_by(|a, b| b.edges.cmp(&a.edges));
    cross_links.truncate(40);

    let mut boundaries: Vec<BoundaryMetric> = boundary_counts
        .into_iter()
        .map(|((boundary, edge_kind, source_langs, target_langs), count)| BoundaryMetric {
            boundary: boundary.to_string(),
            edge_kind: edge_kind.to_string(),
            count,
            source_langs: source_langs.to_string(),
            target_langs: target_langs.to_string(),
        })
        .collect();
    boundaries.sort_by(|a, b| b.count.cmp(&a.count));

    // Top blast-radius hubs (highest in-degree non-corpus files).
    let mut top_hubs: Vec<HubItem> = file_sub
        .iter()
        .filter(|(_, (sub, _, _, is_corpus))| {
            if *is_corpus && subsystem_filter != Some("web/py1000") {
                return false;
            }
            match subsystem_filter {
                None => true,
                Some(f) => sub == f || sub.starts_with(&format!("{f}/")),
            }
        })
        .filter_map(|(path, (sub, lang, loc, _))| {
            let ind = in_deg.get(path).copied().unwrap_or(0);
            let outd = out_deg.get(path).copied().unwrap_or(0);
            if ind == 0 && outd == 0 {
                return None;
            }
            Some(HubItem {
                id: path.clone(),
                file_path: path.clone(),
                lang: lang.clone(),
                subsystem: sub.clone(),
                in_degree: ind,
                out_degree: outd,
                loc: *loc,
            })
        })
        .collect();
    top_hubs.sort_by(|a, b| {
        b.in_degree
            .cmp(&a.in_degree)
            .then_with(|| b.out_degree.cmp(&a.out_degree))
            .then_with(|| a.file_path.cmp(&b.file_path))
    });
    top_hubs.truncate(20);

    let cov = compute_spec_coverage(conn)?;
    let pct = |num: usize, den: usize| -> f64 {
        if den > 0 {
            ((num as f64) * 100.0 / (den as f64) * 10.0).round() / 10.0
        } else {
            0.0
        }
    };
    let spec_impl_pct = pct(cov.direct_impl, cov.total_rules);
    let spec_verify_pct = pct(cov.direct_verify, cov.total_rules);
    let spec_effective_impl_pct = pct(cov.effective_impl, cov.total_rules);
    let spec_effective_verify_pct = pct(cov.effective_verify, cov.total_rules);

    let total_files = subsystems.iter().map(|s| s.files).sum();
    let total_loc = subsystems.iter().map(|s| s.loc).sum();
    let total_symbols = subsystems.iter().map(|s| s.symbols).sum();
    let total_edges: usize = conn
        .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;

    Ok(MapReport {
        scope,
        total_files,
        total_loc,
        corpus_files,
        corpus_loc,
        total_symbols,
        total_edges,
        total_spec_rules: cov.total_rules,
        spec_impl_pct,
        spec_verify_pct,
        spec_effective_impl_pct,
        spec_effective_verify_pct,
        subsystems,
        boundaries,
        top_hubs,
        cross_links,
        spec_chapters: cov.chapters,
    })
}

pub fn run_spec(conn: &Connection, rule_query: &str) -> Result<SpecQueryReport, String> {
    let q = rule_query.trim();
    let mut rule_ids: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1. Exact or prefix match in `spec_rules`.
    {
        let pat = format!("{q}%");
        let mut stmt = conn
            .prepare(
                "SELECT rule_id FROM spec_rules
                 WHERE rule_id = ?1 OR rule_id LIKE ?2 OR chapter = ?1
                 ORDER BY rule_id
                 LIMIT 30",
            )
            .map_err(|e| format!("query spec_rules: {e}"))?;
        let rows = stmt
            .query_map([q, pat.as_str()], |r| r.get::<_, String>(0))
            .map_err(|e| format!("read spec_rules: {e}"))?;
        for rid in rows.flatten() {
            if seen.insert(rid.clone()) {
                rule_ids.push(rid);
            }
        }
    }

    // 2. Also include rules referenced in `edges` even if not yet defined in `spec_rules`.
    if rule_ids.is_empty() {
        let pat = format!("{q}%");
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT dst_id FROM edges
                 WHERE edge_kind IN ('spec_impl', 'spec_verify')
                   AND (dst_id = ?1 OR dst_id LIKE ?2)
                 ORDER BY dst_id
                 LIMIT 30",
            )
            .map_err(|e| format!("query spec edges: {e}"))?;
        let rows = stmt
            .query_map([q, pat.as_str()], |r| r.get::<_, String>(0))
            .map_err(|e| format!("read spec edges: {e}"))?;
        for rid in rows.flatten() {
            if seen.insert(rid.clone()) {
                rule_ids.push(rid);
            }
        }
    }

    let mut rules = Vec::new();
    for rid in rule_ids {
        let def: Option<(String, usize, String, String, String)> = conn
            .query_row(
                "SELECT file_path, line, title, level, chapter FROM spec_rules WHERE rule_id = ?1",
                [&rid],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get::<_, i64>(1)? as usize,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                    ))
                },
            )
            .ok();

        let (defined_in, line, title, level, chapter) = match def {
            Some((f, l, t, lv, c)) => (Some(f), Some(l), t, lv, c),
            None => (None, None, String::new(), String::new(), String::new()),
        };

        let refines = load_rule_links(conn, "SELECT dst_id FROM edges WHERE src_id = ?1 AND edge_kind = 'spec_refines'", &rid);
        let refined_by = load_rule_links(conn, "SELECT src_id FROM edges WHERE dst_id = ?1 AND edge_kind = 'spec_refines'", &rid);
        let impl_sites = load_spec_sites(conn, &rid, "spec_impl");
        let verify_sites = load_spec_sites(conn, &rid, "spec_verify");

        rules.push(SpecRuleDetail {
            rule_id: rid,
            defined_in,
            line,
            title,
            level,
            chapter,
            refines,
            refined_by,
            impl_sites,
            verify_sites,
        });
    }

    Ok(SpecQueryReport {
        query: q.to_string(),
        rules,
    })
}

fn load_rule_links(conn: &Connection, sql: &str, rid: &str) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare(sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([rid], |r| r.get::<_, String>(0)) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

fn load_spec_sites(conn: &Connection, rid: &str, edge_kind: &str) -> Vec<SpecSite> {
    let sql = "SELECT e.file_path, e.line, COALESCE(f.lang, ''), COALESCE(f.subsystem, ''),
                      CASE WHEN e.src_type = 'symbol' THEN e.src_id ELSE NULL END
               FROM edges e
               LEFT JOIN files f ON f.path = e.file_path
               WHERE e.dst_id = ?1 AND e.edge_kind = ?2
               ORDER BY e.file_path, e.line";
    let Ok(mut stmt) = conn.prepare(sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([rid, edge_kind], |r| {
        Ok(SpecSite {
            file_path: r.get(0)?,
            line: r.get::<_, i64>(1)? as usize,
            lang: r.get(2)?,
            subsystem: r.get(3)?,
            symbol: r.get(4)?,
        })
    }) else {
        return Vec::new();
    };
    // Deduplicate same file:line (preferring symbol-attached entry when present).
    let mut by_loc: BTreeMap<(String, usize), SpecSite> = BTreeMap::new();
    for s in rows.flatten() {
        let key = (s.file_path.clone(), s.line);
        match by_loc.get(&key) {
            Some(prev) if prev.symbol.is_some() => {}
            _ => {
                by_loc.insert(key, s);
            }
        }
    }
    by_loc.into_values().collect()
}

pub struct SpecCoverageTotals {
    pub chapters: Vec<SpecChapterCoverage>,
    pub total_rules: usize,
    pub direct_impl: usize,
    pub direct_verify: usize,
    pub effective_impl: usize,
    pub effective_verify: usize,
    pub effective_impl_set: HashSet<String>,
    pub effective_verify_set: HashSet<String>,
}

pub fn compute_spec_coverage(conn: &Connection) -> Result<SpecCoverageTotals, String> {
    let mut impl_counts: HashMap<String, usize> = HashMap::new();
    let mut verify_counts: HashMap<String, usize> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT dst_id, edge_kind, COUNT(DISTINCT file_path || ':' || line)
                 FROM edges
                 WHERE edge_kind IN ('spec_impl', 'spec_verify')
                 GROUP BY dst_id, edge_kind",
            )
            .map_err(|e| format!("spec coverage edges: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as usize,
                ))
            })
            .map_err(|e| format!("read spec edges: {e}"))?;
        for (rid, kind, cnt) in rows.flatten() {
            if kind == "spec_impl" {
                impl_counts.insert(rid, cnt);
            } else {
                verify_counts.insert(rid, cnt);
            }
        }
    }

    // Load `spec_refines` and `spec_parts`: child -> parent. If any child is covered, parent is transitively covered.
    let mut child_to_parents: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT src_id, dst_id FROM edges WHERE edge_kind IN ('spec_refines', 'spec_parts')",
    ) {
        if let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            for (child, parent) in rows.flatten() {
                child_to_parents.entry(child).or_default().push(parent);
            }
        }
    }

    let propagate = |direct: &HashMap<String, usize>| -> HashSet<String> {
        let mut covered: HashSet<String> = direct
            .iter()
            .filter(|(_, &c)| c > 0)
            .map(|(k, _)| k.clone())
            .collect();
        let mut stack: Vec<String> = covered.iter().cloned().collect();
        while let Some(curr) = stack.pop() {
            if let Some(parents) = child_to_parents.get(&curr) {
                for p in parents {
                    if covered.insert(p.clone()) {
                        stack.push(p.clone());
                    }
                }
            }
        }
        covered
    };
    let effective_impl_set = propagate(&impl_counts);
    let effective_verify_set = propagate(&verify_counts);

    let mut chapters: BTreeMap<String, SpecChapterCoverage> = BTreeMap::new();
    let mut total_rules = 0usize;
    let mut direct_impl = 0usize;
    let mut direct_verify = 0usize;
    let mut effective_impl = 0usize;
    let mut effective_verify = 0usize;

    {
        let mut stmt = conn
            .prepare("SELECT rule_id, chapter FROM spec_rules")
            .map_err(|e| format!("read spec_rules: {e}"))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| format!("map spec_rules: {e}"))?;
        for (rid, chapter) in rows.flatten() {
            total_rules += 1;
            let ic = impl_counts.get(&rid).copied().unwrap_or(0);
            let vc = verify_counts.get(&rid).copied().unwrap_or(0);
            let eff_i = effective_impl_set.contains(&rid);
            let eff_v = effective_verify_set.contains(&rid);
            if ic > 0 {
                direct_impl += 1;
            }
            if vc > 0 {
                direct_verify += 1;
            }
            if eff_i {
                effective_impl += 1;
            }
            if eff_v {
                effective_verify += 1;
            }
            let entry = chapters
                .entry(chapter.clone())
                .or_insert_with(|| SpecChapterCoverage {
                    chapter,
                    rules: 0,
                    impl_covered: 0,
                    verify_covered: 0,
                    effective_impl_covered: 0,
                    effective_verify_covered: 0,
                    impl_sites: 0,
                    verify_sites: 0,
                });
            entry.rules += 1;
            if ic > 0 {
                entry.impl_covered += 1;
                entry.impl_sites += ic;
            }
            if vc > 0 {
                entry.verify_covered += 1;
                entry.verify_sites += vc;
            }
            if eff_i {
                entry.effective_impl_covered += 1;
            }
            if eff_v {
                entry.effective_verify_covered += 1;
            }
        }
    }

    let mut list: Vec<SpecChapterCoverage> = chapters.into_values().collect();
    list.sort_by(|a, b| b.rules.cmp(&a.rules).then_with(|| a.chapter.cmp(&b.chapter)));
    Ok(SpecCoverageTotals {
        chapters: list,
        total_rules,
        direct_impl,
        direct_verify,
        effective_impl,
        effective_verify,
        effective_impl_set,
        effective_verify_set,
    })
}

pub fn run_stats(conn: &Connection, db_path: &Path) -> Result<GraphStats, String> {
    let repo_root: String = conn
        .query_row("SELECT value FROM meta WHERE key = 'repo_root'", [], |r| r.get(0))
        .unwrap_or_default();
    let last_indexed_unix_ms: u64 = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'last_indexed_unix_ms'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let last_extract_ms: u64 = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'last_extract_ms'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let files: usize = conn
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let loc: usize = conn
        .query_row("SELECT COALESCE(SUM(loc), 0) FROM files", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let symbols: usize = conn
        .query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let edges: usize = conn
        .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;

    let mut files_by_lang = BTreeMap::new();
    let mut loc_by_lang = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT lang, COUNT(*), COALESCE(SUM(loc), 0) FROM files GROUP BY lang") {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)? as usize,
                r.get::<_, i64>(2)? as usize,
            ))
        }) {
            for (l, c, lc) in rows.flatten() {
                files_by_lang.insert(l.clone(), c);
                loc_by_lang.insert(l, lc);
            }
        }
    }

    let mut symbols_by_kind = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT kind, COUNT(*) FROM symbols GROUP BY kind") {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))) {
            for (k, c) in rows.flatten() {
                symbols_by_kind.insert(k, c);
            }
        }
    }

    let mut edges_by_kind = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT edge_kind, COUNT(*) FROM edges GROUP BY edge_kind") {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))) {
            for (k, c) in rows.flatten() {
                edges_by_kind.insert(k, c);
            }
        }
    }

    let cov = compute_spec_coverage(conn)?;
    let pct = |num: usize, den: usize| -> f64 {
        if den > 0 {
            ((num as f64) * 100.0 / (den as f64) * 10.0).round() / 10.0
        } else {
            0.0
        }
    };
    let spec_impl_pct = pct(cov.direct_impl, cov.total_rules);
    let spec_verify_pct = pct(cov.direct_verify, cov.total_rules);
    let spec_effective_impl_pct = pct(cov.effective_impl, cov.total_rules);
    let spec_effective_verify_pct = pct(cov.effective_verify, cov.total_rules);
    let corpus_files: usize = conn
        .query_row("SELECT COUNT(*) FROM files WHERE is_corpus = 1", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap_or(0) as usize;
    let corpus_loc: usize = conn
        .query_row(
            "SELECT COALESCE(SUM(loc), 0) FROM files WHERE is_corpus = 1",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as usize;
    let vector_files: usize = conn
        .query_row("SELECT COUNT(*) FROM file_vecs", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let vector_dim: usize = conn
        .query_row("SELECT COALESCE(MAX(dim), 0) FROM file_vecs", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap_or(0) as usize;
    let db_bytes = std::fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);

    Ok(GraphStats {
        repo_root,
        db_path: db_path.to_string_lossy().to_string(),
        db_bytes,
        last_indexed_unix_ms,
        last_extract_ms,
        files,
        loc,
        symbols,
        edges,
        spec_rules: cov.total_rules,
        spec_impl_covered: cov.direct_impl,
        spec_verify_covered: cov.direct_verify,
        spec_effective_impl_covered: cov.effective_impl,
        spec_effective_verify_covered: cov.effective_verify,
        spec_impl_pct,
        spec_verify_pct,
        spec_effective_impl_pct,
        spec_effective_verify_pct,
        corpus_files,
        corpus_loc,
        vector_files,
        vector_dim,
        files_by_lang,
        loc_by_lang,
        symbols_by_kind,
        edges_by_kind,
    })
}
