//! 3-way hybrid search: Exact/Prefix + FTS5 BM25 + Vector Space Cosine + Graph Centrality (RRF).

use crate::schema::tokenize_identifier;
use crate::types::{EdgeRef, QueryHit, QueryOptions, QueryReport};
use crate::vectors::{cosine_f32_with_i8_prefix, embed_query};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};

pub fn run_query(
    conn: &Connection,
    raw_query: &str,
    opts: &QueryOptions,
) -> Result<QueryReport, String> {
    let q = raw_query.trim();
    if q.is_empty() {
        return Ok(QueryReport {
            query: String::new(),
            total_hits: 0,
            hits: Vec::new(),
        });
    }
    let limit = if opts.limit == 0 { 15 } else { opts.limit.min(100) };
    let candidate_cap = (limit * 6).max(60) as i64;

    // Precompute degree centrality and vector-space similarity scores for RRF fusion.
    let degree_map = load_file_degrees(conn);
    let vec_scores = compute_vector_scores(conn, q, opts);
    let mut vec_ranks: HashMap<String, (usize, f32)> = HashMap::new();
    for (rank, (path, sim)) in vec_scores.iter().enumerate() {
        vec_ranks.insert(path.clone(), (rank + 1, *sim));
    }

    let mut hits: Vec<QueryHit> = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut seen_symbol_files: HashSet<String> = HashSet::new();

    // 1. Exact and prefix symbol matches (fastest path for symbol lookup like `Bridge` or `runChecksSource`).
    {
        let needle = q.rsplit("::").next().unwrap_or(q);
        let like_pat = format!("{needle}%");
        let mut stmt = conn
            .prepare(
                "SELECT s.id, s.name, s.kind, s.file_path, s.line, s.signature, s.doc, s.lang, s.is_pub, f.subsystem
                 FROM symbols s
                 JOIN files f ON f.path = s.file_path
                 WHERE (s.name = ?1 COLLATE NOCASE OR s.name LIKE ?2 COLLATE NOCASE)
                   AND (?3 IS NULL OR s.lang = ?3)
                   AND (?4 IS NULL OR f.subsystem = ?4 OR f.subsystem LIKE ?4 || '/%')
                 LIMIT ?5",
            )
            .map_err(|e| format!("exact symbol query: {e}"))?;
        let rows = stmt
            .query_map(
                params![needle, like_pat, opts.lang, opts.subsystem, candidate_cap],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)? as usize,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)? != 0,
                        r.get::<_, String>(9)?,
                    ))
                },
            )
            .map_err(|e| format!("read exact symbols: {e}"))?;

        for row in rows.flatten() {
            let (id, name, kind, file_path, line, signature, doc, lang, is_pub, subsystem) = row;
            if !seen_keys.insert(format!("sym:{id}")) {
                continue;
            }
            seen_symbol_files.insert(file_path.clone());
            let exact = name.eq_ignore_ascii_case(needle);
            let mut score = if exact { 45.0 } else { 22.0 };
            score += kind_boost(&kind, is_pub);
            score += centrality_boost(degree_map.get(&file_path).copied().unwrap_or(0));
            let v_score = vec_ranks.get(&file_path).map(|(r, s)| {
                score += rrf_boost(*r, *s, 14.0);
                (*s as f64 * 1000.0).round() / 1000.0
            });
            hits.push(QueryHit {
                hit_type: "symbol".to_string(),
                name,
                kind,
                file_path,
                line,
                lang,
                subsystem,
                is_pub,
                score,
                vector_score: v_score,
                signature,
                doc,
                callers: Vec::new(),
                callees: Vec::new(),
                spec_rules: Vec::new(),
                tsgen_source: None,
                tsgen_outputs: Vec::new(),
            });
        }
    }

    // 2. FTS5 BM25 search over `fts_symbols` (strict AND first, then relaxed OR if sparse).
    let mut fts_exprs: Vec<(String, f64)> = Vec::new();
    let strict_fts = build_fts_query(q, false);
    if !strict_fts.is_empty() {
        fts_exprs.push((strict_fts, 1.0));
    }
    let relaxed_fts = build_fts_query(q, true);
    if !relaxed_fts.is_empty()
        && fts_exprs
            .first()
            .map(|(s, _)| s != &relaxed_fts)
            .unwrap_or(true)
    {
        fts_exprs.push((relaxed_fts, 0.72));
    }

    for (fts_expr, mode_weight) in &fts_exprs {
        if *mode_weight < 1.0 && hits.len() >= limit {
            break;
        }
        let sql = "SELECT s.id, s.name, s.kind, s.file_path, s.line, s.signature, s.doc, s.lang, s.is_pub, f.subsystem,
                          bm25(fts_symbols, 0.0, 10.0, 6.0, 3.0, 2.0, 2.5, 1.5, 0.0, 0.0) AS rank
                   FROM fts_symbols
                   JOIN symbols s ON s.id = fts_symbols.symbol_id
                   JOIN files f ON f.path = s.file_path
                   WHERE fts_symbols MATCH ?1
                     AND (?2 IS NULL OR s.lang = ?2)
                     AND (?3 IS NULL OR f.subsystem = ?3 OR f.subsystem LIKE ?3 || '/%')
                   ORDER BY rank
                   LIMIT ?4";
        if let Ok(mut stmt) = conn.prepare(sql) {
            if let Ok(rows) = stmt.query_map(
                params![fts_expr, opts.lang, opts.subsystem, candidate_cap],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)? as usize,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)? != 0,
                        r.get::<_, String>(9)?,
                        r.get::<_, f64>(10)?,
                    ))
                },
            ) {
                for row in rows.flatten() {
                    let (id, name, kind, file_path, line, signature, doc, lang, is_pub, subsystem, bm25) =
                        row;
                    if !seen_keys.insert(format!("sym:{id}")) {
                        continue;
                    }
                    // SQLite bm25() returns smaller (more negative) values for better matches.
                    let base = (-bm25).clamp(0.1, 40.0) * *mode_weight;
                    let mut score = base + kind_boost(&kind, is_pub);
                    if name.to_ascii_lowercase().contains(&q.to_ascii_lowercase()) {
                        score += 8.0;
                    }
                    score += centrality_boost(degree_map.get(&file_path).copied().unwrap_or(0));
                    let v_score = vec_ranks.get(&file_path).map(|(r, s)| {
                        score += rrf_boost(*r, *s, 16.0);
                        (*s as f64 * 1000.0).round() / 1000.0
                    });
                    hits.push(QueryHit {
                        hit_type: "symbol".to_string(),
                        name,
                        kind,
                        file_path,
                        line,
                        lang,
                        subsystem,
                        is_pub,
                        score,
                        vector_score: v_score,
                        signature,
                        doc,
                        callers: Vec::new(),
                        callees: Vec::new(),
                        spec_rules: Vec::new(),
                        tsgen_source: None,
                        tsgen_outputs: Vec::new(),
                    });
                }
            }
        }

        // 3. FTS5 BM25 search over `fts_files` (catches path, heading, and summary queries).
        let file_sql = "SELECT f.path, f.lang, f.subsystem, f.loc, f.summary, f.headings,
                               bm25(fts_files, 8.0, 2.0, 0.0, 5.0, 3.0, 2.0) AS rank
                        FROM fts_files
                        JOIN files f ON f.path = fts_files.path
                        WHERE fts_files MATCH ?1
                          AND (?2 IS NULL OR f.lang = ?2)
                          AND (?3 IS NULL OR f.subsystem = ?3 OR f.subsystem LIKE ?3 || '/%')
                        ORDER BY rank
                        LIMIT ?4";
        if let Ok(mut stmt) = conn.prepare(file_sql) {
            if let Ok(rows) = stmt.query_map(
                params![fts_expr, opts.lang, opts.subsystem, (limit * 2).max(20) as i64],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)? as usize,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, f64>(6)?,
                    ))
                },
            ) {
                for row in rows.flatten() {
                    let (path, lang, subsystem, loc, summary, headings, bm25) = row;
                    if !seen_keys.insert(format!("file:{path}")) || seen_symbol_files.contains(&path) {
                        continue;
                    }
                    let base = (-bm25).clamp(0.1, 30.0) * *mode_weight;
                    let mut score = base + centrality_boost(degree_map.get(&path).copied().unwrap_or(0));
                    if path.to_ascii_lowercase().contains(&q.to_ascii_lowercase()) {
                        score += 14.0;
                    }
                    let v_score = vec_ranks.get(&path).map(|(r, s)| {
                        score += rrf_boost(*r, *s, 18.0);
                        (*s as f64 * 1000.0).round() / 1000.0
                    });
                    let sig = if !headings.is_empty() {
                        format!("file ({loc} LOC) — {}", headings.chars().take(120).collect::<String>())
                    } else {
                        format!("file ({loc} LOC)")
                    };
                    hits.push(QueryHit {
                        hit_type: "file".to_string(),
                        name: path.rsplit('/').next().unwrap_or(&path).to_string(),
                        kind: "file".to_string(),
                        file_path: path,
                        line: 1,
                        lang,
                        subsystem,
                        is_pub: true,
                        score,
                        vector_score: v_score,
                        signature: sig,
                        doc: summary,
                        callers: Vec::new(),
                        callees: Vec::new(),
                        spec_rules: Vec::new(),
                        tsgen_source: None,
                        tsgen_outputs: Vec::new(),
                    });
                }
            }
        }
    }

    // 4. Pure vector-space semantic candidates (catches conceptual queries when FTS5 AND misses).
    let semantic_floor = if hits.is_empty() { 0.22f32 } else { 0.34f32 };
    for (rank_idx, (path, sim)) in vec_scores.iter().take(limit.max(15)).enumerate() {
        if *sim < semantic_floor {
            continue;
        }
        if seen_symbol_files.contains(path) || !seen_keys.insert(format!("file:{path}")) {
            continue;
        }
        if let Ok((lang, subsystem, loc, summary, headings)) = conn.query_row(
            "SELECT lang, subsystem, loc, summary, headings FROM files WHERE path = ?1",
            [path],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as usize,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        ) {
            let score = (*sim as f64) * 28.0
                + rrf_boost(rank_idx + 1, *sim, 16.0)
                + centrality_boost(degree_map.get(path).copied().unwrap_or(0));
            let sig = if !headings.is_empty() {
                format!("vector match ({loc} LOC) — {}", headings.chars().take(110).collect::<String>())
            } else {
                format!("vector match ({loc} LOC)")
            };
            hits.push(QueryHit {
                hit_type: "vector".to_string(),
                name: path.rsplit('/').next().unwrap_or(path).to_string(),
                kind: "file".to_string(),
                file_path: path.clone(),
                line: 1,
                lang,
                subsystem,
                is_pub: true,
                score,
                vector_score: Some((*sim as f64 * 1000.0).round() / 1000.0),
                signature: sig,
                doc: summary,
                callers: Vec::new(),
                callees: Vec::new(),
                spec_rules: Vec::new(),
                tsgen_source: None,
                tsgen_outputs: Vec::new(),
            });
        }
    }

    // Sort descending by hybrid score, breaking ties deterministically.
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line.cmp(&b.line))
    });
    let total_hits = hits.len();
    hits.truncate(limit);

    // Enrich top results with compact callers, callees, linked spec rules, and tsgen ownership.
    for hit in &mut hits {
        enrich_hit(conn, hit);
        hit.score = (hit.score * 100.0).round() / 100.0;
    }

    Ok(QueryReport {
        query: q.to_string(),
        total_hits,
        hits,
    })
}

fn enrich_hit(conn: &Connection, hit: &mut QueryHit) {
    // Incoming edges (who imports/depends on/generates from this file).
    if let Ok(mut stmt) = conn.prepare(
        "SELECT edge_kind, src_id, file_path, line
         FROM edges
         WHERE dst_id = ?1 AND edge_kind IN ('imports', 'crate_dep', 'tsgen', 'svelte_component', 'wikilink')
         ORDER BY edge_kind, src_id
         LIMIT 6",
    ) {
        if let Ok(rows) = stmt.query_map([&hit.file_path], |r| {
            Ok(EdgeRef {
                kind: r.get(0)?,
                target: r.get(1)?,
                file_path: r.get(2)?,
                line: r.get::<_, i64>(3)? as usize,
            })
        }) {
            hit.callers = rows.flatten().collect();
        }
    }

    // Outgoing edges (what this file imports/depends on).
    if let Ok(mut stmt) = conn.prepare(
        "SELECT edge_kind, dst_id, file_path, line
         FROM edges
         WHERE src_id = ?1 AND edge_kind IN ('imports', 'crate_dep', 'tsgen', 'svelte_component', 'wikilink')
         ORDER BY edge_kind, dst_id
         LIMIT 6",
    ) {
        if let Ok(rows) = stmt.query_map([&hit.file_path], |r| {
            Ok(EdgeRef {
                kind: r.get(0)?,
                target: r.get(1)?,
                file_path: r.get(2)?,
                line: r.get::<_, i64>(3)? as usize,
            })
        }) {
            hit.callees = rows.flatten().collect();
        }
    }

    // Linked spec rules for this file.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT DISTINCT dst_id || ' (' || edge_kind || ')'
         FROM edges
         WHERE file_path = ?1 AND edge_kind IN ('spec_impl', 'spec_verify')
         ORDER BY dst_id
         LIMIT 8",
    ) {
        if let Ok(rows) = stmt.query_map([&hit.file_path], |r| r.get::<_, String>(0)) {
            hit.spec_rules = rows.flatten().collect();
        }
    }

    // `tsgen` bridge provenance.
    hit.tsgen_source = conn
        .query_row(
            "SELECT src_id FROM edges WHERE dst_id = ?1 AND edge_kind = 'tsgen' LIMIT 1",
            [&hit.file_path],
            |r| r.get(0),
        )
        .ok();
    if let Ok(mut stmt) =
        conn.prepare("SELECT dst_id FROM edges WHERE src_id = ?1 AND edge_kind = 'tsgen' LIMIT 6")
    {
        if let Ok(rows) = stmt.query_map([&hit.file_path], |r| r.get::<_, String>(0)) {
            hit.tsgen_outputs = rows.flatten().collect();
        }
    }
}

fn kind_boost(kind: &str, is_pub: bool) -> f64 {
    let base = match kind {
        "spec_rule" => 9.0,
        "trait" | "struct" | "enum" | "class" | "interface" | "component" => 7.0,
        "fn" | "notation" | "subscript" => 5.5,
        "data_table" | "mod" | "crate" => 4.0,
        "type" | "const" | "macro" => 3.5,
        "heading" => 2.5,
        "impl" | "let" => 1.0,
        "check" => 0.2,
        _ => 1.0,
    };
    base + if is_pub { 2.5 } else { 0.0 }
}

fn centrality_boost(degree: usize) -> f64 {
    ((degree as f64) + 1.0).ln() * 2.4
}

/// Reciprocal Rank Fusion boost scaled by cosine similarity.
fn rrf_boost(rank: usize, sim: f32, weight: f64) -> f64 {
    if sim <= 0.05 {
        return 0.0;
    }
    let rrf = 1.0 / (25.0 + rank as f64);
    (rrf * 25.0 * weight * (sim as f64).clamp(0.0, 1.0)) + (sim as f64) * 6.0
}

/// Scan `file_vecs` against the embedded query vector and return top cosine matches.
fn compute_vector_scores(
    conn: &Connection,
    q: &str,
    opts: &QueryOptions,
) -> Vec<(String, f32)> {
    let qv = embed_query(conn, q);
    if qv.iter().all(|&x| x.abs() < 1e-7) {
        return Vec::new();
    }
    let include_corpus = opts
        .subsystem
        .as_deref()
        .map(|s| s.contains("py1000"))
        .unwrap_or(false);
    let sql = "SELECT f.path, v.vec
               FROM file_vecs v
               JOIN files f ON f.path = v.path
               WHERE (?1 = 1 OR f.is_corpus = 0)
                 AND (?2 IS NULL OR f.lang = ?2)
                 AND (?3 IS NULL OR f.subsystem = ?3 OR f.subsystem LIKE ?3 || '/%')";
    let Ok(mut stmt) = conn.prepare(sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(
        params![if include_corpus { 1i64 } else { 0i64 }, opts.lang, opts.subsystem],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)),
    ) else {
        return Vec::new();
    };
    let mut scored: Vec<(String, f32)> = Vec::new();
    for (path, blob) in rows.flatten() {
        let sim = cosine_f32_with_i8_prefix(&qv, &blob);
        if sim > 0.14 {
            scored.push((path, sim));
        }
    }
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(80);
    scored
}

fn load_file_degrees(conn: &Connection) -> HashMap<String, usize> {
    let mut map: HashMap<String, usize> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT dst_id, COUNT(*) FROM edges WHERE dst_type = 'file' GROUP BY dst_id",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))) {
            for (k, v) in rows.flatten() {
                *map.entry(k).or_insert(0) += v * 2;
            }
        }
    }
    if let Ok(mut stmt) = conn.prepare(
        "SELECT src_id, COUNT(*) FROM edges WHERE src_type = 'file' GROUP BY src_id",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))) {
            for (k, v) in rows.flatten() {
                *map.entry(k).or_insert(0) += v;
            }
        }
    }
    map
}

/// Sanitize arbitrary user text into a safe FTS5 MATCH query with camelCase/snake_case equivalence.
pub fn build_fts_query(raw: &str, relaxed_or: bool) -> String {
    let mut clauses: Vec<String> = Vec::new();
    let mut seen_words: HashSet<String> = HashSet::new();

    for piece in raw.split_whitespace() {
        let cleaned: String = piece
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '/'))
            .collect();
        if cleaned.is_empty() || !seen_words.insert(cleaned.to_ascii_lowercase()) {
            continue;
        }
        let escaped = cleaned.replace('"', "\"\"");
        let subs: Vec<String> = tokenize_identifier(&cleaned)
            .split_whitespace()
            .filter(|s| s.len() >= 2)
            .map(|s| format!("\"{}\"*", s.replace('"', "\"\"")))
            .collect();
        if subs.len() >= 2 {
            clauses.push(format!("(\"{escaped}\"* OR ({}))", subs.join(" AND ")));
        } else {
            clauses.push(format!("\"{escaped}\"*"));
        }
        if clauses.len() >= 6 {
            break;
        }
    }
    if relaxed_or && clauses.len() >= 2 {
        clauses.join(" OR ")
    } else {
        clauses.join(" AND ")
    }
}
