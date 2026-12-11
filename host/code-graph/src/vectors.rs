//! Zero-model hybrid lexical + structural vector space, 2D PCA projection, K-means clustering,
//! spec-rule embedding, and optional external (EmbeddingGemma / `sembed`) vector import.

use crate::schema::tokenize_identifier;
use crate::types::{VectorCluster, VectorPoint};
use rusqlite::{params, Connection};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub const LEX_DIM: usize = 256;
pub const STRUCT_DIM: usize = 64;
pub const TOTAL_DIM: usize = LEX_DIM + STRUCT_DIM;

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "from", "this", "that", "into", "when", "then", "else", "only",
    "true", "false", "none", "some", "null", "void", "auto", "pub", "let", "mut", "var", "const",
    "fn", "def", "func", "function", "return", "struct", "enum", "impl", "trait", "class", "type",
    "interface", "export", "import", "use", "mod", "crate", "super", "self", "src", "lib", "main",
    "index", "host", "web", "str", "int", "float", "bool", "string", "number", "any", "new", "get",
    "set", "run", "test", "tests", "check", "lit", "mimas", "rs", "ts", "js", "svelte", "md", "typ",
];

/// Fast deterministic SplitMix64 mixer.
#[inline]
fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

/// Deterministic FNV-1a 64-bit hash of a byte slice.
#[inline]
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Add a weighted term into a subspace via 2-probe signed random projection.
#[inline]
fn project_term(vec: &mut [f32], key: &str, weight: f32) {
    let dim = vec.len();
    if dim == 0 || weight == 0.0 {
        return;
    }
    let h1 = mix64(fnv1a(key.as_bytes()));
    let h2 = mix64(h1 ^ 0x517cc1b727220a95);
    let idx1 = (h1 as usize) % dim;
    let sign1 = if (h1 >> 63) == 0 { 1.0 } else { -1.0 };
    let idx2 = (h2 as usize) % dim;
    let sign2 = if (h2 >> 63) == 0 { 1.0 } else { -1.0 };
    vec[idx1] += sign1 * weight;
    vec[idx2] += sign2 * (weight * 0.7);
}

fn is_stop_word(w: &str) -> bool {
    w.len() < 2 || STOP_WORDS.contains(&w)
}

/// Extract normalized lowercase tokens + short character 4-grams from arbitrary code/prose text.
pub fn extract_terms(text: &str, include_ngrams: bool) -> Vec<String> {
    let split = tokenize_identifier(text);
    let mut out = Vec::new();
    for raw in split.split(|c: char| !c.is_alphanumeric()) {
        if raw.len() < 2 || raw.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let w = raw.to_ascii_lowercase();
        if is_stop_word(&w) {
            continue;
        }
        if include_ngrams && w.len() >= 5 && w.len() <= 24 {
            let bytes = w.as_bytes();
            for i in 0..=bytes.len().saturating_sub(4).min(6) {
                if let Ok(g) = std::str::from_utf8(&bytes[i..i + 4]) {
                    out.push(format!("~{g}"));
                }
            }
        }
        out.push(w);
    }
    out
}

pub fn normalize_in_place(v: &mut [f32]) -> f32 {
    let norm_sq: f32 = v.iter().map(|x| x * x).sum();
    let norm = norm_sq.sqrt();
    if norm > 1e-8 {
        let inv = 1.0 / norm;
        for x in v.iter_mut() {
            *x *= inv;
        }
    }
    norm
}

pub fn quantize_i8(unit: &[f32]) -> Vec<u8> {
    unit.iter()
        .map(|&x| (x * 127.0).round().clamp(-127.0, 127.0) as i8 as u8)
        .collect()
}

pub fn dequantize_i8(blob: &[u8]) -> Vec<f32> {
    blob.iter().map(|&b| (b as i8) as f32 / 127.0).collect()
}

/// Fast cosine similarity between two unit-normalized `i8`-quantized blobs (over the overlapping prefix).
#[inline]
pub fn cosine_i8(a: &[u8], b: &[u8]) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut dot: i32 = 0;
    let mut na: i32 = 0;
    let mut nb: i32 = 0;
    for i in 0..n {
        let xa = (a[i] as i8) as i32;
        let xb = (b[i] as i8) as i32;
        dot += xa * xb;
        na += xa * xa;
        nb += xb * xb;
    }
    if na == 0 || nb == 0 {
        return 0.0;
    }
    (dot as f32) / ((na as f32).sqrt() * (nb as f32).sqrt())
}

/// Cosine similarity between a float query vector (length `LEX_DIM`) and the lexical prefix of a stored blob.
#[inline]
pub fn cosine_f32_with_i8_prefix(q: &[f32], blob: &[u8]) -> f32 {
    let n = q.len().min(blob.len());
    if n == 0 {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut nb_sq = 0.0f32;
    for i in 0..n {
        let b = (blob[i] as i8) as f32;
        dot += q[i] * b;
        nb_sq += b * b;
    }
    if nb_sq < 1e-6 {
        return 0.0;
    }
    dot / nb_sq.sqrt()
}

/// Embed a search query into the 128-dim IDF-weighted lexical subspace (unit normalized).
pub fn embed_query(conn: &Connection, query: &str) -> Vec<f32> {
    let mut qv = vec![0.0f32; LEX_DIM];
    let terms = extract_terms(query, true);
    if terms.is_empty() {
        return qv;
    }
    let mut idf_stmt = conn.prepare("SELECT idf FROM idf_terms WHERE term = ?1").ok();
    for term in terms {
        let base_w = if term.starts_with('~') { 0.45 } else { 1.0 };
        let idf: f32 = idf_stmt
            .as_mut()
            .and_then(|s| s.query_row([&term], |r| r.get::<_, f64>(0)).ok())
            .map(|v| v as f32)
            .unwrap_or(2.2);
        project_term(&mut qv, &term, base_w * idf);
    }
    normalize_in_place(&mut qv);
    qv
}

struct FileBag {
    path: String,
    lang: String,
    subsystem: String,
    loc: usize,
    is_corpus: bool,
    term_weights: HashMap<String, f32>,
}

/// Rebuild `file_vecs`, `spec_vecs`, `idf_terms`, 2D PCA coordinates, and `vector_clusters`
/// directly from the indexed SQLite tables. Preserves externally imported vectors (`source = 'external'`).
pub fn rebuild_vectors(conn: &mut Connection) -> Result<usize, String> {
    // 1. Load file metadata + summaries + headings.
    let mut bags: Vec<FileBag> = Vec::new();
    let mut path_to_idx: HashMap<String, usize> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT path, lang, subsystem, loc, summary, headings, is_corpus
                 FROM files
                 ORDER BY path",
            )
            .map_err(|e| format!("vec load files: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? as usize,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)? != 0,
                ))
            })
            .map_err(|e| format!("vec map files: {e}"))?;
        for (path, lang, subsystem, loc, summary, headings, is_corpus) in rows.flatten() {
            let mut tw: HashMap<String, f32> = HashMap::new();
            for t in extract_terms(&path, true) {
                let w = if t.starts_with('~') { 0.35 } else { 1.6 };
                *tw.entry(t).or_insert(0.0) += w;
            }
            for t in extract_terms(&headings, false) {
                *tw.entry(t).or_insert(0.0) += 1.3;
            }
            for t in extract_terms(&summary, false) {
                *tw.entry(t).or_insert(0.0) += 0.9;
            }
            let idx = bags.len();
            path_to_idx.insert(path.clone(), idx);
            bags.push(FileBag {
                path,
                lang,
                subsystem,
                loc,
                is_corpus,
                term_weights: tw,
            });
        }
    }

    if bags.is_empty() {
        return Ok(0);
    }

    // 2. Add symbol names and docs into each file's term bag (capped per file for speed).
    {
        let mut stmt = conn
            .prepare("SELECT file_path, name, doc, kind FROM symbols")
            .map_err(|e| format!("vec load symbols: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| format!("vec map symbols: {e}"))?;
        let mut sym_count: Vec<usize> = vec![0; bags.len()];
        for (fp, name, doc, kind) in rows.flatten() {
            let Some(&idx) = path_to_idx.get(&fp) else {
                continue;
            };
            if sym_count[idx] >= 120 || kind == "check" {
                continue;
            }
            sym_count[idx] += 1;
            let bag = &mut bags[idx].term_weights;
            for t in extract_terms(&name, true) {
                let w = if t.starts_with('~') { 0.3 } else { 1.2 };
                let e = bag.entry(t).or_insert(0.0);
                *e = (*e + w).min(6.0);
            }
            if !doc.is_empty() {
                for t in extract_terms(&doc, false).into_iter().take(16) {
                    let e = bag.entry(t).or_insert(0.0);
                    *e = (*e + 0.55).min(4.0);
                }
            }
        }
    }

    // 3. Compute smoothed IDF across non-corpus documents (or all if all are corpus).
    let n_docs = bags.iter().filter(|b| !b.is_corpus).count().max(1) as f32;
    let mut df: HashMap<String, usize> = HashMap::new();
    for b in &bags {
        if b.is_corpus && bags.len() > 20 {
            continue;
        }
        for k in b.term_weights.keys() {
            *df.entry(k.clone()).or_insert(0) += 1;
        }
    }
    let idf_map: HashMap<String, f32> = df
        .into_iter()
        .map(|(k, c)| (k, ((n_docs + 1.0) / (c as f32 + 1.0)).ln() + 1.0))
        .collect();

    // 4. Build weighted undirected graph adjacency for the 64-dim structural subspace.
    let mut adj: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    let mut in_deg: HashMap<String, usize> = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT src_id, dst_id, edge_kind FROM edges")
            .map_err(|e| format!("vec load edges: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| format!("vec map edges: {e}"))?;
        for (src, dst, kind) in rows.flatten() {
            let w = match kind.as_str() {
                "tsgen" => 2.5,
                "crate_dep" => 1.8,
                "svelte_component" => 1.6,
                "imports" => 1.4,
                "spec_impl" | "spec_verify" => 1.4,
                "wikilink" => 1.2,
                "spec_refines" | "spec_parts" => 1.5,
                _ => 0.6,
            };
            *in_deg.entry(dst.clone()).or_insert(0) += 1;
            let e_src = adj.entry(src.clone()).or_default();
            if e_src.len() < 48 {
                e_src.push((dst.clone(), w));
            }
            let e_dst = adj.entry(dst).or_default();
            if e_dst.len() < 48 {
                e_dst.push((src, w * 0.9));
            }
        }
    }

    // Preserve any externally imported vectors (e.g., EmbeddingGemma 2) by path.
    let mut external_paths: HashSet<String> = HashSet::new();
    if let Ok(mut stmt) = conn.prepare("SELECT path FROM file_vecs WHERE source = 'external'") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for p in rows.flatten() {
                external_paths.insert(p);
            }
        }
    }

    // 5. Assemble 320-dim unit vectors for every file (top-48 highest TF-IDF terms to avoid hash crowding).
    let mut all_vecs: Vec<Vec<f32>> = Vec::with_capacity(bags.len());
    for bag in &bags {
        let mut weighted_terms: Vec<(&str, f32)> = bag
            .term_weights
            .iter()
            .map(|(term, tf)| {
                let idf = idf_map.get(term).copied().unwrap_or(1.5);
                let w = (1.0 + tf.ln().max(0.0)) * idf;
                (term.as_str(), w)
            })
            .collect();
        weighted_terms.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        weighted_terms.truncate(48);

        let mut lex = [0.0f32; LEX_DIM];
        for (term, w) in weighted_terms {
            project_term(&mut lex, term, w);
        }
        let lex_norm = normalize_in_place(&mut lex);

        let mut struc = [0.0f32; STRUCT_DIM];
        let mut has_struct = false;
        if let Some(nbrs) = adj.get(&bag.path) {
            has_struct = !nbrs.is_empty();
            project_term(&mut struc, &bag.path, 1.0);
            for (n1, w1) in nbrs {
                project_term(&mut struc, n1, *w1 * 0.7);
                if let Some(nbrs2) = adj.get(n1) {
                    for (n2, w2) in nbrs2.iter().take(12) {
                        if n2 != &bag.path {
                            project_term(&mut struc, n2, (*w1 * *w2).sqrt() * 0.25);
                        }
                    }
                }
            }
        }
        let struct_norm = if has_struct {
            normalize_in_place(&mut struc)
        } else {
            0.0
        };

        let mut full = vec![0.0f32; TOTAL_DIM];
        let (wl, ws) = if lex_norm > 1e-6 && struct_norm > 1e-6 {
            (0.74f32, 0.67f32)
        } else if lex_norm > 1e-6 {
            (1.0f32, 0.0f32)
        } else {
            (0.0f32, 1.0f32)
        };
        for i in 0..LEX_DIM {
            full[i] = lex[i] * wl;
        }
        for i in 0..STRUCT_DIM {
            full[LEX_DIM + i] = struc[i] * ws;
        }
        normalize_in_place(&mut full);
        all_vecs.push(full);
    }

    // 6. 2D PCA via centered power iteration (fast, deterministic, pure Rust).
    let coords = project_2d_pca(&all_vecs, &bags);

    // 7. K-means++ clustering over non-corpus files.
    let active_indices: Vec<usize> = (0..bags.len()).filter(|&i| !bags[i].is_corpus).collect();
    let k = (active_indices.len() / 20).clamp(1, 12).min(active_indices.len().max(1));
    let (assignments, cluster_rows) = cluster_vectors(&all_vecs, &bags, &coords, &in_deg, &active_indices, k);

    // 8. Embed spec rules into the exact same 192-dim space (`spec_vecs`).
    let mut spec_rows: Vec<(String, Vec<u8>)> = Vec::new();
    {
        let mut stmt = conn
            .prepare("SELECT rule_id, title, chapter FROM spec_rules")
            .map_err(|e| format!("vec load spec_rules: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| format!("vec map spec_rules: {e}"))?;
        for (rule_id, title, chapter) in rows.flatten() {
            let mut lex = [0.0f32; LEX_DIM];
            let text = format!("{rule_id} {title} {chapter}");
            for t in extract_terms(&text, true) {
                let base_w = if t.starts_with('~') { 0.4 } else { 1.3 };
                let idf = idf_map.get(&t).copied().unwrap_or(2.0);
                project_term(&mut lex, &t, base_w * idf);
            }
            let lex_norm = normalize_in_place(&mut lex);

            let mut struc = [0.0f32; STRUCT_DIM];
            let mut has_s = false;
            if let Some(nbrs) = adj.get(&rule_id) {
                has_s = !nbrs.is_empty();
                project_term(&mut struc, &rule_id, 0.8);
                for (n1, w1) in nbrs {
                    project_term(&mut struc, n1, *w1 * 0.65);
                }
            }
            let s_norm = if has_s { normalize_in_place(&mut struc) } else { 0.0 };

            let mut full = vec![0.0f32; TOTAL_DIM];
            let (wl, ws) = if lex_norm > 1e-6 && s_norm > 1e-6 {
                (0.82f32, 0.57f32)
            } else {
                (1.0f32, 0.0f32)
            };
            for i in 0..LEX_DIM {
                full[i] = lex[i] * wl;
            }
            for i in 0..STRUCT_DIM {
                full[LEX_DIM + i] = struc[i] * ws;
            }
            normalize_in_place(&mut full);
            spec_rows.push((rule_id, quantize_i8(&full)));
        }
    }

    // 9. Persist everything in one fast transaction.
    let tx = conn
        .transaction()
        .map_err(|e| format!("vec begin tx: {e}"))?;
    tx.execute("DELETE FROM file_vecs WHERE source != 'external'", [])
        .map_err(|e| format!("clear file_vecs: {e}"))?;
    tx.execute("DELETE FROM spec_vecs", [])
        .map_err(|e| format!("clear spec_vecs: {e}"))?;
    tx.execute("DELETE FROM vector_clusters", [])
        .map_err(|e| format!("clear vector_clusters: {e}"))?;
    tx.execute("DELETE FROM idf_terms", [])
        .map_err(|e| format!("clear idf_terms: {e}"))?;

    {
        let mut ins_fv = tx
            .prepare(
                "INSERT INTO file_vecs (path, dim, source, norm, vec, x2d, y2d, cluster_id)
                 VALUES (?1, ?2, 'hybrid', 1.0, ?3, ?4, ?5, ?6)
                 ON CONFLICT(path) DO UPDATE SET
                   x2d = excluded.x2d, y2d = excluded.y2d, cluster_id = excluded.cluster_id",
            )
            .map_err(|e| format!("prepare ins_fv: {e}"))?;
        for i in 0..bags.len() {
            let (x2d, y2d) = coords[i];
            let cid = assignments[i] as i64;
            if external_paths.contains(&bags[i].path) {
                tx.execute(
                    "UPDATE file_vecs SET x2d = ?1, y2d = ?2, cluster_id = ?3 WHERE path = ?4",
                    params![x2d, y2d, cid, bags[i].path],
                )
                .map_err(|e| format!("update ext fv: {e}"))?;
            } else {
                let blob = quantize_i8(&all_vecs[i]);
                ins_fv
                    .execute(params![
                        bags[i].path,
                        TOTAL_DIM as i64,
                        blob,
                        x2d,
                        y2d,
                        cid
                    ])
                    .map_err(|e| format!("insert fv: {e}"))?;
            }
        }

        let mut ins_sv = tx
            .prepare("INSERT OR REPLACE INTO spec_vecs (rule_id, dim, norm, vec) VALUES (?1, ?2, 1.0, ?3)")
            .map_err(|e| format!("prepare ins_sv: {e}"))?;
        for (rid, blob) in &spec_rows {
            ins_sv
                .execute(params![rid, TOTAL_DIM as i64, blob])
                .map_err(|e| format!("insert sv: {e}"))?;
        }

        let mut ins_cl = tx
            .prepare(
                "INSERT INTO vector_clusters
                 (cluster_id, label, dominant_subsystem, primary_lang, files, loc, cx, cy, top_files)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .map_err(|e| format!("prepare ins_cl: {e}"))?;
        for c in &cluster_rows {
            ins_cl
                .execute(params![
                    c.cluster_id as i64,
                    c.label,
                    c.dominant_subsystem,
                    c.primary_lang,
                    c.files as i64,
                    c.loc as i64,
                    c.cx,
                    c.cy,
                    c.top_files.join(" | ")
                ])
                .map_err(|e| format!("insert cluster: {e}"))?;
        }

        // Persist top 25,000 non-ngram terms + salient n-grams for query-time IDF weighting.
        let mut ins_idf = tx
            .prepare("INSERT OR REPLACE INTO idf_terms (term, idf) VALUES (?1, ?2)")
            .map_err(|e| format!("prepare ins_idf: {e}"))?;
        for (term, idf) in &idf_map {
            if !term.starts_with('~') || *idf >= 2.0 {
                ins_idf
                    .execute(params![term, *idf as f64])
                    .map_err(|e| format!("insert idf: {e}"))?;
            }
        }
    }

    tx.commit().map_err(|e| format!("vec commit: {e}"))?;
    Ok(bags.len())
}

/// Centered 2D PCA via deterministic power iteration (top 2 principal components).
fn project_2d_pca(vecs: &[Vec<f32>], bags: &[FileBag]) -> Vec<(f64, f64)> {
    let n = vecs.len();
    if n == 0 {
        return Vec::new();
    }
    let active: Vec<usize> = (0..n).filter(|&i| !bags[i].is_corpus).collect();
    let sample = if active.is_empty() {
        (0..n).collect::<Vec<_>>()
    } else {
        active
    };
    let m = sample.len() as f32;
    let mut mean = [0.0f32; TOTAL_DIM];
    for &idx in &sample {
        let v = &vecs[idx];
        for d in 0..TOTAL_DIM {
            mean[d] += v[d];
        }
    }
    for x in &mut mean {
        *x /= m;
    }

    // Power iteration for PC1
    let mut pc1 = [0.0f32; TOTAL_DIM];
    for d in 0..TOTAL_DIM {
        pc1[d] = if d % 2 == 0 { 1.0 } else { -0.5 };
    }
    normalize_in_place(&mut pc1);
    for _ in 0..24 {
        let mut next = [0.0f32; TOTAL_DIM];
        for &idx in &sample {
            let v = &vecs[idx];
            let mut dot = 0.0f32;
            for d in 0..TOTAL_DIM {
                dot += (v[d] - mean[d]) * pc1[d];
            }
            for d in 0..TOTAL_DIM {
                next[d] += (v[d] - mean[d]) * dot;
            }
        }
        if normalize_in_place(&mut next) < 1e-7 {
            break;
        }
        pc1 = next;
    }

    // Power iteration for PC2 orthogonal to PC1
    let mut pc2 = [0.0f32; TOTAL_DIM];
    for d in 0..TOTAL_DIM {
        pc2[d] = if d % 3 == 0 { -1.0 } else { 0.7 };
    }
    orthogonalize(&mut pc2, &pc1);
    normalize_in_place(&mut pc2);
    for _ in 0..24 {
        let mut next = [0.0f32; TOTAL_DIM];
        for &idx in &sample {
            let v = &vecs[idx];
            let mut dot = 0.0f32;
            for d in 0..TOTAL_DIM {
                dot += (v[d] - mean[d]) * pc2[d];
            }
            for d in 0..TOTAL_DIM {
                next[d] += (v[d] - mean[d]) * dot;
            }
        }
        orthogonalize(&mut next, &pc1);
        if normalize_in_place(&mut next) < 1e-7 {
            break;
        }
        pc2 = next;
    }

    let mut raw: Vec<(f32, f32)> = Vec::with_capacity(n);
    let mut max_abs_x = 1e-6f32;
    let mut max_abs_y = 1e-6f32;
    for v in vecs {
        let mut x = 0.0f32;
        let mut y = 0.0f32;
        for d in 0..TOTAL_DIM {
            let c = v[d] - mean[d];
            x += c * pc1[d];
            y += c * pc2[d];
        }
        max_abs_x = max_abs_x.max(x.abs());
        max_abs_y = max_abs_y.max(y.abs());
        raw.push((x, y));
    }

    raw.into_iter()
        .map(|(x, y)| {
            let nx = ((x / max_abs_x) as f64 * 1000.0).round() / 1000.0;
            let ny = ((y / max_abs_y) as f64 * 1000.0).round() / 1000.0;
            (nx, ny)
        })
        .collect()
}

fn orthogonalize(v: &mut [f32; TOTAL_DIM], basis: &[f32; TOTAL_DIM]) {
    let mut dot = 0.0f32;
    for d in 0..TOTAL_DIM {
        dot += v[d] * basis[d];
    }
    for d in 0..TOTAL_DIM {
        v[d] -= dot * basis[d];
    }
}

fn cluster_vectors(
    vecs: &[Vec<f32>],
    bags: &[FileBag],
    coords: &[(f64, f64)],
    in_deg: &HashMap<String, usize>,
    active: &[usize],
    k: usize,
) -> (Vec<usize>, Vec<VectorCluster>) {
    let n = vecs.len();
    let mut assign = vec![0usize; n];
    if active.is_empty() || k == 0 {
        return (assign, Vec::new());
    }

    // Deterministic farthest-point seeding (k-means++ greedy)
    let mut centroids: Vec<Vec<f32>> = Vec::with_capacity(k);
    centroids.push(vecs[active[0]].clone());
    let mut min_dist = vec![f32::MAX; active.len()];
    for _ in 1..k {
        let last = centroids.last().unwrap();
        let mut best_pos = 0usize;
        let mut best_d = -1.0f32;
        for (pos, &idx) in active.iter().enumerate() {
            let sim: f32 = vecs[idx].iter().zip(last.iter()).map(|(a, b)| a * b).sum();
            let d = 1.0 - sim;
            if d < min_dist[pos] {
                min_dist[pos] = d;
            }
            if min_dist[pos] > best_d {
                best_d = min_dist[pos];
                best_pos = pos;
            }
        }
        centroids.push(vecs[active[best_pos]].clone());
    }

    // 10 iterations of spherical k-means
    for _ in 0..10 {
        let mut sums = vec![vec![0.0f32; TOTAL_DIM]; k];
        let mut counts = vec![0usize; k];
        for &idx in active {
            let v = &vecs[idx];
            let mut best_c = 0usize;
            let mut best_s = f32::NEG_INFINITY;
            for (c, cent) in centroids.iter().enumerate() {
                let s: f32 = v.iter().zip(cent.iter()).map(|(a, b)| a * b).sum();
                if s > best_s {
                    best_s = s;
                    best_c = c;
                }
            }
            assign[idx] = best_c;
            counts[best_c] += 1;
            for d in 0..TOTAL_DIM {
                sums[best_c][d] += v[d];
            }
        }
        for c in 0..k {
            if counts[c] > 0 {
                normalize_in_place(&mut sums[c]);
                centroids[c] = sums[c].clone();
            }
        }
    }

    // Assign corpus files to their nearest centroid (for completeness) without affecting cluster stats.
    for idx in 0..n {
        if bags[idx].is_corpus {
            let v = &vecs[idx];
            let mut best_c = 0usize;
            let mut best_s = f32::NEG_INFINITY;
            for (c, cent) in centroids.iter().enumerate() {
                let s: f32 = v.iter().zip(cent.iter()).map(|(a, b)| a * b).sum();
                if s > best_s {
                    best_s = s;
                    best_c = c;
                }
            }
            assign[idx] = best_c;
        }
    }

    let mut clusters = Vec::new();
    for c in 0..k {
        let members: Vec<usize> = active.iter().copied().filter(|&i| assign[i] == c).collect();
        if members.is_empty() {
            continue;
        }
        let mut sub_counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut lang_counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut loc_sum = 0usize;
        let mut cx = 0.0f64;
        let mut cy = 0.0f64;
        for &idx in &members {
            *sub_counts.entry(&bags[idx].subsystem).or_insert(0) += 1;
            *lang_counts.entry(&bags[idx].lang).or_insert(0) += 1;
            loc_sum += bags[idx].loc;
            cx += coords[idx].0;
            cy += coords[idx].1;
        }
        let dominant_subsystem = sub_counts
            .into_iter()
            .max_by_key(|(_, cnt)| *cnt)
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| "root".to_string());
        let primary_lang = lang_counts
            .into_iter()
            .max_by_key(|(_, cnt)| *cnt)
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| "other".to_string());
        cx = ((cx / members.len() as f64) * 1000.0).round() / 1000.0;
        cy = ((cy / members.len() as f64) * 1000.0).round() / 1000.0;

        let mut ranked = members.clone();
        ranked.sort_by(|&a, &b| {
            let da = in_deg.get(&bags[a].path).copied().unwrap_or(0);
            let db = in_deg.get(&bags[b].path).copied().unwrap_or(0);
            db.cmp(&da).then_with(|| bags[b].loc.cmp(&bags[a].loc))
        });
        let top_files: Vec<String> = ranked
            .iter()
            .take(3)
            .map(|&i| bags[i].path.clone())
            .collect();
        let label = format!("{dominant_subsystem} ({primary_lang})");

        clusters.push(VectorCluster {
            cluster_id: c,
            label,
            dominant_subsystem,
            primary_lang,
            files: members.len(),
            loc: loc_sum,
            cx,
            cy,
            top_files,
        });
    }
    clusters.sort_by(|a, b| b.files.cmp(&a.files));
    (assign, clusters)
}

/// Import external dense vectors (e.g., EmbeddingGemma 2 / `sembed` JSONL: `{"path":"...","vec":[...]}`).
pub fn import_external_vectors(conn: &mut Connection, jsonl_path: &Path) -> Result<usize, String> {
    let file = File::open(jsonl_path)
        .map_err(|e| format!("open vector jsonl {}: {e}", jsonl_path.display()))?;
    let reader = BufReader::new(file);

    let tx = conn
        .transaction()
        .map_err(|e| format!("import vec begin tx: {e}"))?;
    let mut imported = 0usize;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO file_vecs (path, dim, source, norm, vec, x2d, y2d, cluster_id)
                 VALUES (?1, ?2, 'external', 1.0, ?3, 0.0, 0.0, 0)
                 ON CONFLICT(path) DO UPDATE SET
                   dim = excluded.dim, source = 'external', norm = 1.0, vec = excluded.vec",
            )
            .map_err(|e| format!("prepare import vec: {e}"))?;

        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                continue;
            };
            let Some(path) = v.get("path").and_then(|x| x.as_str()) else {
                continue;
            };
            let Some(arr) = v.get("vec").and_then(|x| x.as_array()) else {
                continue;
            };
            let mut floats: Vec<f32> = arr
                .iter()
                .filter_map(|x| x.as_f64().map(|f| f as f32))
                .collect();
            if floats.is_empty() {
                continue;
            }
            normalize_in_place(&mut floats);
            let blob = quantize_i8(&floats);
            stmt.execute(params![path, floats.len() as i64, blob])
                .map_err(|e| format!("insert external vec {path}: {e}"))?;
            imported += 1;
        }
    }
    tx.commit().map_err(|e| format!("import vec commit: {e}"))?;
    Ok(imported)
}

/// Load vector clusters stored in SQLite.
pub fn load_clusters(conn: &Connection) -> Vec<VectorCluster> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT cluster_id, label, dominant_subsystem, primary_lang, files, loc, cx, cy, top_files
         FROM vector_clusters
         ORDER BY files DESC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        let tf: String = r.get(8)?;
        Ok(VectorCluster {
            cluster_id: r.get::<_, i64>(0)? as usize,
            label: r.get(1)?,
            dominant_subsystem: r.get(2)?,
            primary_lang: r.get(3)?,
            files: r.get::<_, i64>(4)? as usize,
            loc: r.get::<_, i64>(5)? as usize,
            cx: r.get(6)?,
            cy: r.get(7)?,
            top_files: tf
                .split(" | ")
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
        })
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

/// Load top salient 2D constellation points for visualization (highest hub degree + LOC per subsystem).
pub fn load_constellation_points(conn: &Connection, limit: usize) -> Vec<VectorPoint> {
    let mut in_deg: HashMap<String, usize> = HashMap::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT dst_id, COUNT(*) FROM edges WHERE dst_type = 'file' GROUP BY dst_id")
    {
        if let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))
        {
            for (p, c) in rows.flatten() {
                in_deg.insert(p, c);
            }
        }
    }

    let Ok(mut stmt) = conn.prepare(
        "SELECT f.path, f.lang, f.subsystem, f.loc, v.x2d, v.y2d, v.cluster_id
         FROM file_vecs v
         JOIN files f ON f.path = v.path
         WHERE f.is_corpus = 0",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok(VectorPoint {
            path: r.get(0)?,
            lang: r.get(1)?,
            subsystem: r.get(2)?,
            loc: r.get::<_, i64>(3)? as usize,
            in_degree: 0,
            x: r.get(4)?,
            y: r.get(5)?,
            cluster_id: r.get::<_, i64>(6)? as usize,
        })
    }) else {
        return Vec::new();
    };

    let mut pts: Vec<VectorPoint> = rows
        .flatten()
        .map(|mut p| {
            p.in_degree = in_deg.get(&p.path).copied().unwrap_or(0);
            p
        })
        .collect();
    pts.sort_by(|a, b| {
        b.in_degree
            .cmp(&a.in_degree)
            .then_with(|| b.loc.cmp(&a.loc))
            .then_with(|| a.path.cmp(&b.path))
    });
    pts.truncate(limit);
    pts
}
