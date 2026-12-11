//! Vector-space architectural analyzers:
//! - `run_dupes`: cross-language & intra-repo near-duplicate mining + Part (B) refactor manifest
//! - `run_drift`: subsystem misplacement outliers + god-file symbol-affinity split clustering
//! - `run_suggest_spec`: nearest-neighbor `r[impl]`/`r[verify]` candidates for uncovered spec rules

use crate::extract::walk::is_test_path;
use crate::map::compute_spec_coverage;
use crate::types::{
    DriftOutlier, DriftReport, DupesReport, DuplicatePair, GodFileSplit, RefactorManifest,
    RepeatedStub, SpecCandidate, SpecSuggestion, SplitModule, SuggestSpecReport,
};
use crate::vectors::{
    cosine_i8, dequantize_i8, extract_terms, normalize_in_place, LEX_DIM, TOTAL_DIM,
};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};

struct CodeVecRow {
    path: String,
    lang: String,
    subsystem: String,
    loc: usize,
    blob: Vec<u8>,
}

/// Fast near-duplicate file mining using signed top-K dimension LSH buckets + exact `i8` cosine,
/// paired with the structured post-merge Part (B) refactor manifest.
pub fn run_dupes(
    conn: &Connection,
    min_sim: f64,
    cross_lang_only: bool,
    limit: usize,
) -> Result<DupesReport, String> {
    let threshold = min_sim.clamp(0.5, 0.99) as f32;
    let max_out = if limit == 0 { 25 } else { limit.min(100) };

    // Load known `tsgen` pairs so expected Mimas -> .gen.ts links aren't reported as accidental dupes.
    let mut tsgen_pairs: HashSet<(String, String)> = HashSet::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT src_id, dst_id FROM edges WHERE edge_kind = 'tsgen'")
    {
        if let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            for (a, b) in rows.flatten() {
                tsgen_pairs.insert((a.clone(), b.clone()));
                tsgen_pairs.insert((b, a));
            }
        }
    }

    // Load non-corpus code files with >= 15 LOC.
    let mut rows_vec: Vec<CodeVecRow> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT f.path, f.lang, f.subsystem, f.loc, v.vec
                 FROM file_vecs v
                 JOIN files f ON f.path = v.path
                 WHERE f.is_corpus = 0
                   AND f.loc >= 15
                   AND f.lang IN ('rust', 'lina', 'mimas', 'ts', 'tsx', 'js', 'svelte', 'python', 'shell')
                 ORDER BY f.path",
            )
            .map_err(|e| format!("dupes load vecs: {e}"))?;
        let mapped = stmt
            .query_map([], |r| {
                Ok(CodeVecRow {
                    path: r.get(0)?,
                    lang: r.get(1)?,
                    subsystem: r.get(2)?,
                    loc: r.get::<_, i64>(3)? as usize,
                    blob: r.get(4)?,
                })
            })
            .map_err(|e| format!("dupes map vecs: {e}"))?;
        for r in mapped.flatten() {
            rows_vec.push(r);
        }
    }

    let scanned_files = rows_vec.len();

    // Build signed top-4 lexical dimension buckets so candidate generation is O(N) instead of O(N^2).
    let mut buckets: HashMap<u16, Vec<usize>> = HashMap::new();
    for (idx, row) in rows_vec.iter().enumerate() {
        let lex_len = row.blob.len().min(LEX_DIM);
        let mut top = [(0u16, 0i32); 4];
        for d in 0..lex_len {
            let val = (row.blob[d] as i8) as i32;
            let mag = val.abs();
            if mag > top[3].1 {
                let code = (d as u16) * 2 + if val >= 0 { 0 } else { 1 };
                top[3] = (code, mag);
                for j in (1..4).rev() {
                    if top[j].1 > top[j - 1].1 {
                        top.swap(j, j - 1);
                    }
                }
            }
        }
        for &(code, mag) in &top {
            if mag >= 14 {
                buckets.entry(code).or_default().push(idx);
            }
        }
    }

    let mut seen_pairs: HashSet<(usize, usize)> = HashSet::new();
    let mut pairs: Vec<DuplicatePair> = Vec::new();

    for members in buckets.values() {
        if members.len() < 2 || members.len() > 600 {
            continue;
        }
        for a_pos in 0..members.len() {
            let i = members[a_pos];
            for &j in &members[(a_pos + 1)..] {
                let (lo, hi) = if i < j { (i, j) } else { (j, i) };
                if !seen_pairs.insert((lo, hi)) {
                    continue;
                }
                let ra = &rows_vec[lo];
                let rb = &rows_vec[hi];
                if cross_lang_only && ra.lang == rb.lang {
                    continue;
                }
                if tsgen_pairs.contains(&(ra.path.clone(), rb.path.clone())) {
                    continue;
                }
                // Compare lexical subspace so structural neighbors aren't false-flagged as duplicate code.
                let lex_sim = cosine_i8(
                    &ra.blob[..ra.blob.len().min(LEX_DIM)],
                    &rb.blob[..rb.blob.len().min(LEX_DIM)],
                );
                if lex_sim < threshold {
                    continue;
                }
                let full_sim = cosine_i8(&ra.blob, &rb.blob);
                let combined = (lex_sim * 0.7 + full_sim * 0.3) as f64;
                if (combined as f32) < threshold * 0.92 {
                    continue;
                }
                let kind = if ra.lang != rb.lang {
                    "cross_language_overlap"
                } else if is_test_path(&ra.path) && is_test_path(&rb.path) {
                    "similar_test"
                } else if ra.subsystem != rb.subsystem {
                    "cross_subsystem_dupe"
                } else {
                    "near_duplicate"
                };
                pairs.push(DuplicatePair {
                    file_a: ra.path.clone(),
                    file_b: rb.path.clone(),
                    lang_a: ra.lang.clone(),
                    lang_b: rb.lang.clone(),
                    subsystem_a: ra.subsystem.clone(),
                    subsystem_b: rb.subsystem.clone(),
                    loc_a: ra.loc,
                    loc_b: rb.loc,
                    similarity: (combined * 1000.0).round() / 1000.0,
                    kind: kind.to_string(),
                });
            }
        }
    }

    pairs.sort_by(|a, b| {
        b.similarity
            .partial_cmp(&a.similarity)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.file_a.cmp(&b.file_a))
    });
    let total_pairs = pairs.len();
    pairs.truncate(max_out);

    let manifest = build_refactor_manifest(conn)?;

    Ok(DupesReport {
        min_similarity: (threshold as f64 * 1000.0).round() / 1000.0,
        cross_lang_only,
        scanned_files,
        total_pairs,
        pairs,
        manifest,
    })
}

pub fn build_refactor_manifest(conn: &Connection) -> Result<RefactorManifest, String> {
    let tsgen_files: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM files WHERE subsystem = 'web/src' AND path LIKE '%.gen.%'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as usize;
    let ts_shim_files: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM files WHERE subsystem = 'web/src' AND path NOT LIKE '%.gen.%' AND loc <= 10",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as usize;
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

    let mut repeated_extern_stubs = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT s.name, s.kind, f.subsystem, COUNT(DISTINCT s.file_path) AS cnt, MIN(s.signature)
         FROM symbols s
         JOIN files f ON f.path = s.file_path
         WHERE f.subsystem = 'web/memex' AND s.kind IN ('struct', 'enum')
         GROUP BY s.name, s.kind, f.subsystem
         HAVING cnt >= 10
         ORDER BY cnt DESC
         LIMIT 12",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(RepeatedStub {
                name: r.get(0)?,
                kind: r.get(1)?,
                subsystem: r.get(2)?,
                file_count: r.get::<_, i64>(3)? as usize,
                sample_signature: r.get(4)?,
            })
        }) {
            repeated_extern_stubs = rows.flatten().collect();
        }
    }

    let mut duplicated_extern_fns = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT s.name, s.kind, f.subsystem, COUNT(DISTINCT s.file_path) AS cnt, MIN(s.signature)
         FROM symbols s
         JOIN files f ON f.path = s.file_path
         WHERE f.subsystem = 'web/memex' AND s.kind = 'fn'
           AND s.name NOT IN ('new', 'default', 'init', 'run', 'reset', 'render', 'update', 'step', 'draw', 'tick')
         GROUP BY s.name, s.kind, f.subsystem
         HAVING cnt >= 12
         ORDER BY cnt DESC
         LIMIT 12",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(RepeatedStub {
                name: r.get(0)?,
                kind: r.get(1)?,
                subsystem: r.get(2)?,
                file_count: r.get::<_, i64>(3)? as usize,
                sample_signature: r.get(4)?,
            })
        }) {
            duplicated_extern_fns = rows.flatten().collect();
        }
    }

    Ok(RefactorManifest {
        ts_shim_files,
        tsgen_files,
        corpus_files,
        corpus_loc,
        repeated_extern_stubs,
        duplicated_extern_fns,
    })
}

/// Detect subsystem drift outliers (files closer to another subsystem's vector centroid than their own)
/// and propose internal split modules for god files by clustering their symbols in token space.
pub fn run_drift(conn: &Connection, limit: usize, god_loc: usize) -> Result<DriftReport, String> {
    let max_out = if limit == 0 { 20 } else { limit.min(100) };
    let god_threshold = if god_loc == 0 { 2500 } else { god_loc };

    // Load non-corpus code file vectors.
    let mut files: Vec<(String, String, String, usize, Vec<f32>)> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT f.path, f.lang, f.subsystem, f.loc, v.vec
                 FROM file_vecs v
                 JOIN files f ON f.path = v.path
                 WHERE f.is_corpus = 0
                   AND f.loc >= 20
                   AND f.lang IN ('rust', 'lina', 'mimas', 'ts', 'tsx', 'js', 'svelte', 'python')",
            )
            .map_err(|e| format!("drift load files: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                let blob: Vec<u8> = r.get(4)?;
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? as usize,
                    dequantize_i8(&blob),
                ))
            })
            .map_err(|e| format!("drift map files: {e}"))?;
        for r in rows.flatten() {
            if r.4.len() == TOTAL_DIM {
                files.push(r);
            }
        }
    }

    // Compute per-subsystem centroids (require >= 4 files so small folders don't create noisy centroids).
    let mut sub_sums: HashMap<String, (Vec<f32>, usize)> = HashMap::new();
    for (_, _, sub, _, vec) in &files {
        let entry = sub_sums
            .entry(sub.clone())
            .or_insert_with(|| (vec![0.0f32; TOTAL_DIM], 0));
        for d in 0..TOTAL_DIM {
            entry.0[d] += vec[d];
        }
        entry.1 += 1;
    }

    let mut centroids: Vec<(String, Vec<f32>)> = Vec::new();
    for (sub, (mut sum, cnt)) in sub_sums {
        if cnt >= 4 {
            normalize_in_place(&mut sum);
            centroids.push((sub, sum));
        }
    }
    let centroid_map: HashMap<String, usize> = centroids
        .iter()
        .enumerate()
        .map(|(i, (s, _))| (s.clone(), i))
        .collect();

    let mut outliers: Vec<DriftOutlier> = Vec::new();
    for (path, lang, sub, loc, vec) in &files {
        let Some(&own_idx) = centroid_map.get(sub) else {
            continue;
        };
        let own_sim = dot_f32(vec, &centroids[own_idx].1);
        let mut best_sub = None;
        let mut best_sim = f32::NEG_INFINITY;
        for (c_idx, (c_sub, c_vec)) in centroids.iter().enumerate() {
            if c_idx == own_idx {
                continue;
            }
            // Don't suggest moving production code into test/e2e folders or vice-versa.
            let is_test_sub = c_sub.ends_with("/e2e") || c_sub.ends_with("/test");
            let own_test_sub = sub.ends_with("/e2e") || sub.ends_with("/test");
            if is_test_sub != own_test_sub {
                continue;
            }
            let s = dot_f32(vec, c_vec);
            if s > best_sim {
                best_sim = s;
                best_sub = Some(c_sub.clone());
            }
        }
        if let Some(suggested) = best_sub {
            let margin = best_sim - own_sim;
            if margin >= 0.08 && best_sim >= 0.35 {
                outliers.push(DriftOutlier {
                    file_path: path.clone(),
                    lang: lang.clone(),
                    current_subsystem: sub.clone(),
                    suggested_subsystem: suggested,
                    own_similarity: ((own_sim as f64) * 1000.0).round() / 1000.0,
                    suggested_similarity: ((best_sim as f64) * 1000.0).round() / 1000.0,
                    margin: ((margin as f64) * 1000.0).round() / 1000.0,
                    loc: *loc,
                });
            }
        }
    }

    outliers.sort_by(|a, b| {
        b.margin
            .partial_cmp(&a.margin)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.loc.cmp(&a.loc))
    });
    outliers.truncate(max_out);

    let god_file_splits = compute_god_file_splits(conn, god_threshold)?;

    Ok(DriftReport {
        scanned_subsystems: centroids.len(),
        outliers,
        god_file_splits,
    })
}

fn compute_god_file_splits(conn: &Connection, god_loc: usize) -> Result<Vec<GodFileSplit>, String> {
    let mut in_deg: HashMap<String, usize> = HashMap::new();
    let mut out_deg: HashMap<String, usize> = HashMap::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT dst_id, COUNT(*) FROM edges WHERE dst_type='file' GROUP BY dst_id")
    {
        if let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))
        {
            for (p, c) in rows.flatten() {
                in_deg.insert(p, c);
            }
        }
    }
    if let Ok(mut stmt) =
        conn.prepare("SELECT src_id, COUNT(*) FROM edges WHERE src_type='file' GROUP BY src_id")
    {
        if let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))
        {
            for (p, c) in rows.flatten() {
                out_deg.insert(p, c);
            }
        }
    }

    let mut god_rows: Vec<(String, String, String, usize)> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT path, lang, subsystem, loc
                 FROM files
                 WHERE is_corpus = 0
                   AND loc >= ?1
                   AND lang IN ('rust', 'ts', 'svelte', 'lina', 'mimas')
                 ORDER BY loc DESC
                 LIMIT 8",
            )
            .map_err(|e| format!("god files query: {e}"))?;
        let rows = stmt
            .query_map([god_loc as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? as usize,
                ))
            })
            .map_err(|e| format!("god files map: {e}"))?;
        for r in rows.flatten() {
            god_rows.push(r);
        }
    }

    let mut splits = Vec::new();
    for (path, lang, sub, loc) in god_rows {
        let mut syms: Vec<(String, String)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT name, doc FROM symbols WHERE file_path = ?1 AND kind IN ('fn','struct','enum','trait','class','interface')",
        ) {
            if let Ok(rows) = stmt.query_map([&path], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                syms = rows.flatten().collect();
            }
        }
        let symbol_count = syms.len();
        // Group symbols by their dominant identifier/doc prefix domain token (clean, human-readable split proposals).
        let mut topic_groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, doc) in &syms {
            let terms = extract_terms(name, false);
            let topic = terms
                .first()
                .cloned()
                .or_else(|| extract_terms(doc, false).into_iter().next())
                .unwrap_or_else(|| "core".to_string());
            topic_groups.entry(topic).or_default().push(name.clone());
        }
        let mut ranked: Vec<(String, Vec<String>)> = topic_groups
            .into_iter()
            .filter(|(_, v)| v.len() >= 3)
            .collect();
        ranked.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

        let suggested_modules: Vec<SplitModule> = ranked
            .into_iter()
            .take(5)
            .map(|(topic, mut names)| {
                names.sort();
                names.dedup();
                let count = names.len();
                SplitModule {
                    module_hint: topic,
                    symbol_count: count,
                    sample_symbols: names.into_iter().take(5).collect(),
                }
            })
            .collect();

        splits.push(GodFileSplit {
            file_path: path.clone(),
            lang,
            subsystem: sub,
            loc,
            in_degree: in_deg.get(&path).copied().unwrap_or(0),
            out_degree: out_deg.get(&path).copied().unwrap_or(0),
            symbol_count,
            suggested_modules,
        });
    }
    Ok(splits)
}

/// Match uncovered spec rules (respecting transitive `spec_refines` coverage) against code and
/// test files in vector space to propose concrete `r[impl]` and `r[verify]` attachment candidates.
pub fn run_suggest_spec(
    conn: &Connection,
    chapter_filter: Option<&str>,
    limit: usize,
) -> Result<SuggestSpecReport, String> {
    let max_out = if limit == 0 { 20 } else { limit.min(80) };
    let cov = compute_spec_coverage(conn)?;

    // Load code & test candidate files with their vectors and top pub symbol.
    let mut top_sym_by_file: HashMap<String, String> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT file_path, name FROM symbols WHERE is_pub = 1 AND kind IN ('fn','struct','trait','enum','class') ORDER BY line",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (fp, nm) in rows.flatten() {
                top_sym_by_file.entry(fp).or_insert(nm);
            }
        }
    }

    let mut impl_pool: Vec<CodeVecRow> = Vec::new();
    let mut verify_pool: Vec<CodeVecRow> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT f.path, f.lang, f.subsystem, f.loc, v.vec
                 FROM file_vecs v
                 JOIN files f ON f.path = v.path
                 WHERE f.is_corpus = 0
                   AND f.lang IN ('rust', 'lina', 'mimas', 'ts', 'tsx', 'js', 'svelte')",
            )
            .map_err(|e| format!("suggest_spec load files: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(CodeVecRow {
                    path: r.get(0)?,
                    lang: r.get(1)?,
                    subsystem: r.get(2)?,
                    loc: r.get::<_, i64>(3)? as usize,
                    blob: r.get(4)?,
                })
            })
            .map_err(|e| format!("suggest_spec map files: {e}"))?;
        for r in rows.flatten() {
            if is_test_path(&r.path) {
                verify_pool.push(r);
            } else {
                impl_pool.push(r);
            }
        }
    }

    // Load uncovered spec rules + their vectors.
    let mut uncovered: Vec<(String, String, String, String, Vec<u8>, bool, bool)> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT r.rule_id, r.chapter, r.level, r.title, v.vec
                 FROM spec_rules r
                 JOIN spec_vecs v ON v.rule_id = r.rule_id
                 ORDER BY r.chapter, r.rule_id",
            )
            .map_err(|e| format!("suggest_spec load rules: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Vec<u8>>(4)?,
                ))
            })
            .map_err(|e| format!("suggest_spec map rules: {e}"))?;
        for (rid, ch, lvl, title, blob) in rows.flatten() {
            if let Some(cf) = chapter_filter {
                if ch != cf && !rid.starts_with(cf) {
                    continue;
                }
            }
            let has_impl = cov.effective_impl_set.contains(&rid);
            let has_ver = cov.effective_verify_set.contains(&rid);
            if has_impl && has_ver {
                continue;
            }
            uncovered.push((rid, ch, lvl, title, blob, !has_impl, !has_ver));
        }
    }

    let total_uncovered = uncovered.len();
    let mut suggestions = Vec::new();

    for (rid, ch, lvl, title, rblob, need_impl, need_ver) in uncovered.into_iter().take(max_out) {
        let missing = match (need_impl, need_ver) {
            (true, true) => "impl+verify",
            (true, false) => "impl",
            (false, true) => "verify",
            (false, false) => continue,
        };

        let impl_candidates = if need_impl {
            top_candidates(&rblob, &ch, &impl_pool, &top_sym_by_file, 3)
        } else {
            Vec::new()
        };
        let verify_candidates = if need_ver {
            top_candidates(&rblob, &ch, &verify_pool, &top_sym_by_file, 3)
        } else {
            Vec::new()
        };

        suggestions.push(SpecSuggestion {
            rule_id: rid,
            chapter: ch,
            level: lvl,
            title,
            missing: missing.to_string(),
            impl_candidates,
            verify_candidates,
        });
    }

    Ok(SuggestSpecReport {
        chapter_filter: chapter_filter.map(str::to_string),
        total_uncovered,
        suggestions,
    })
}

fn top_candidates(
    rule_blob: &[u8],
    chapter: &str,
    pool: &[CodeVecRow],
    top_sym: &HashMap<String, String>,
    k: usize,
) -> Vec<SpecCandidate> {
    let ch_lower = chapter.to_ascii_lowercase();
    let mut scored: Vec<(f32, &CodeVecRow)> = Vec::new();
    for row in pool {
        let lex_sim = cosine_i8(
            &rule_blob[..rule_blob.len().min(LEX_DIM)],
            &row.blob[..row.blob.len().min(LEX_DIM)],
        );
        let full_sim = cosine_i8(rule_blob, &row.blob);
        let mut s = lex_sim * 0.78 + full_sim * 0.22;
        if row.path.to_ascii_lowercase().contains(&ch_lower)
            || row.subsystem.to_ascii_lowercase().contains(&ch_lower)
        {
            s += 0.08;
        }
        if s > 0.16 {
            scored.push((s, row));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored
        .into_iter()
        .take(k)
        .map(|(s, r)| SpecCandidate {
            file_path: r.path.clone(),
            lang: r.lang.clone(),
            subsystem: r.subsystem.clone(),
            similarity: ((s as f64) * 1000.0).round() / 1000.0,
            top_symbol: top_sym.get(&r.path).cloned(),
        })
        .collect()
}

#[inline]
fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}
