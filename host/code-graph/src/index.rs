//! Full extraction and fast incremental SQLite indexing engine.

use crate::extract::rust::extract_cargo_graph;
use crate::extract::walk::{is_corpus_path, sha256_hex, walk_repo, WalkedFile};
use crate::extract::extract_file;
use crate::schema::{clear_all, init_schema, tokenize_identifier};
use crate::types::ExtractStats;
use crate::vectors;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

struct ExistingFile {
    mtime: i64,
    size: u64,
    sha256: String,
}

pub fn run_extract(
    conn: &mut Connection,
    repo_root: &Path,
    db_path: &Path,
    incremental: bool,
) -> Result<ExtractStats, String> {
    let started = Instant::now();
    init_schema(conn).map_err(|e| format!("init schema: {e}"))?;

    let walked = walk_repo(repo_root).map_err(|e| format!("walk repo: {e}"))?;
    let scanned_files = walked.len();

    let all_files: HashSet<String> = walked.iter().map(|f| f.rel_path.clone()).collect();
    let mut stem_index: HashMap<String, Vec<String>> = HashMap::new();
    for f in &walked {
        if let Some(stem) = Path::new(&f.rel_path).file_stem().and_then(|s| s.to_str()) {
            let clean_stem = stem.trim_end_matches(".gen").trim_end_matches(".svelte");
            stem_index
                .entry(clean_stem.to_string())
                .or_default()
                .push(f.rel_path.clone());
            if clean_stem != stem {
                stem_index
                    .entry(stem.to_string())
                    .or_default()
                    .push(f.rel_path.clone());
            }
        }
    }

    let mut existing: HashMap<String, ExistingFile> = HashMap::new();
    if incremental {
        let mut stmt = conn
            .prepare("SELECT path, mtime, size, sha256 FROM files")
            .map_err(|e| format!("query existing files: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    ExistingFile {
                        mtime: r.get::<_, i64>(1)?,
                        size: r.get::<_, i64>(2)? as u64,
                        sha256: r.get::<_, String>(3)?,
                    },
                ))
            })
            .map_err(|e| format!("read existing files: {e}"))?;
        for row in rows.flatten() {
            existing.insert(row.0, row.1);
        }
    }

    // Identify removed files and files needing re-extraction.
    let removed_paths: Vec<String> = if incremental {
        existing
            .keys()
            .filter(|p| !all_files.contains(*p))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };

    let mut to_index: Vec<(&WalkedFile, String, String)> = Vec::new();
    let mut skipped_files = 0usize;

    for f in &walked {
        if incremental {
            if let Some(prev) = existing.get(&f.rel_path) {
                if prev.mtime == f.mtime && prev.size == f.size {
                    skipped_files += 1;
                    continue;
                }
            }
        }
        let Ok(bytes) = fs::read(&f.abs_path) else {
            continue;
        };
        let hash = sha256_hex(&bytes);
        if incremental {
            if let Some(prev) = existing.get(&f.rel_path) {
                if prev.sha256 == hash {
                    // Touch mtime/size so the next update hits the O(1) stat fast-path.
                    let _ = conn.execute(
                        "UPDATE files SET mtime = ?1, size = ?2 WHERE path = ?3",
                        params![f.mtime, f.size as i64, f.rel_path],
                    );
                    skipped_files += 1;
                    continue;
                }
            }
        }
        let content = String::from_utf8_lossy(&bytes).into_owned();
        to_index.push((f, hash, content));
    }

    // Run `cargo metadata` on full extract or when Cargo.toml changed.
    let cargo_changed = !incremental
        || existing.is_empty()
        || to_index.iter().any(|(f, _, _)| f.rel_path.ends_with("Cargo.toml"))
        || removed_paths.iter().any(|p| p.ends_with("Cargo.toml"));

    let cargo_graph = if cargo_changed {
        Some(extract_cargo_graph(repo_root))
    } else {
        None
    };

    let empty_crates = HashMap::new();
    let crate_roots = cargo_graph
        .as_ref()
        .map(|g| &g.crate_roots)
        .unwrap_or(&empty_crates);

    let tx = conn
        .transaction()
        .map_err(|e| format!("begin transaction: {e}"))?;

    if !incremental {
        clear_all(&tx).map_err(|e| format!("clear tables: {e}"))?;
    } else {
        for p in &removed_paths {
            delete_file_rows(&tx, p).map_err(|e| format!("delete removed file {p}: {e}"))?;
        }
    }

    let mut indexed_files = 0usize;
    {
        let mut ins_file = tx
            .prepare(
                "INSERT INTO files (path, lang, subsystem, loc, mtime, size, sha256, summary, headings, is_corpus)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(path) DO UPDATE SET
                   lang=excluded.lang, subsystem=excluded.subsystem, loc=excluded.loc,
                   mtime=excluded.mtime, size=excluded.size, sha256=excluded.sha256,
                   summary=excluded.summary, headings=excluded.headings, is_corpus=excluded.is_corpus",
            )
            .map_err(|e| format!("prepare ins_file: {e}"))?;
        let mut ins_sym = tx
            .prepare(
                "INSERT OR REPLACE INTO symbols (id, file_path, name, kind, line, signature, doc, lang, is_pub)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .map_err(|e| format!("prepare ins_sym: {e}"))?;
        let mut ins_edge = tx
            .prepare(
                "INSERT INTO edges (src_type, src_id, dst_type, dst_id, edge_kind, file_path, line)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .map_err(|e| format!("prepare ins_edge: {e}"))?;
        let mut ins_rule = tx
            .prepare(
                "INSERT OR REPLACE INTO spec_rules (rule_id, file_path, line, title, level, chapter)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .map_err(|e| format!("prepare ins_rule: {e}"))?;
        let mut ins_fts_sym = tx
            .prepare(
                "INSERT INTO fts_symbols (symbol_id, name, tokens, signature, doc, file_path, subsystem, lang, kind)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .map_err(|e| format!("prepare ins_fts_sym: {e}"))?;
        let mut ins_fts_file = tx
            .prepare(
                "INSERT INTO fts_files (path, subsystem, lang, headings, summary, symbols_text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .map_err(|e| format!("prepare ins_fts_file: {e}"))?;

        for (wf, hash, content) in &to_index {
            if incremental && existing.contains_key(&wf.rel_path) {
                delete_file_rows(&tx, &wf.rel_path)
                    .map_err(|e| format!("refresh file {}: {e}", wf.rel_path))?;
            }
            let loc = content.lines().count();
            let ext = extract_file(
                &wf.rel_path,
                &wf.lang,
                content,
                &all_files,
                &stem_index,
                crate_roots,
            );
            let headings_joined = ext.headings.join(" | ");
            let is_corpus = if is_corpus_path(&wf.rel_path) { 1i64 } else { 0i64 };
            ins_file
                .execute(params![
                    wf.rel_path,
                    wf.lang,
                    wf.subsystem,
                    loc as i64,
                    wf.mtime,
                    wf.size as i64,
                    hash,
                    ext.summary,
                    headings_joined,
                    is_corpus
                ])
                .map_err(|e| format!("insert file {}: {e}", wf.rel_path))?;

            let mut sym_names = Vec::with_capacity(ext.symbols.len());
            for s in &ext.symbols {
                ins_sym
                    .execute(params![
                        s.id,
                        s.file_path,
                        s.name,
                        s.kind,
                        s.line as i64,
                        s.signature,
                        s.doc,
                        s.lang,
                        if s.is_pub { 1 } else { 0 }
                    ])
                    .map_err(|e| format!("insert symbol {}: {e}", s.id))?;
                let tokens = tokenize_identifier(&s.name);
                ins_fts_sym
                    .execute(params![
                        s.id,
                        s.name,
                        tokens,
                        s.signature,
                        s.doc,
                        s.file_path,
                        wf.subsystem,
                        s.lang,
                        s.kind
                    ])
                    .map_err(|e| format!("insert fts_symbol {}: {e}", s.id))?;
                if sym_names.len() < 80 {
                    sym_names.push(s.name.as_str());
                }
            }

            for e in &ext.edges {
                ins_edge
                    .execute(params![
                        e.src_type,
                        e.src_id,
                        e.dst_type,
                        e.dst_id,
                        e.edge_kind,
                        e.file_path,
                        e.line as i64
                    ])
                    .map_err(|err| format!("insert edge: {err}"))?;
            }

            for r in &ext.spec_rules {
                ins_rule
                    .execute(params![
                        r.rule_id,
                        r.file_path,
                        r.line as i64,
                        r.title,
                        r.level,
                        r.chapter
                    ])
                    .map_err(|err| format!("insert spec_rule {}: {err}", r.rule_id))?;
            }

            let symbols_text = sym_names.join(" ");
            ins_fts_file
                .execute(params![
                    wf.rel_path,
                    wf.subsystem,
                    wf.lang,
                    headings_joined,
                    ext.summary,
                    symbols_text
                ])
                .map_err(|err| format!("insert fts_file {}: {err}", wf.rel_path))?;

            indexed_files += 1;
        }

        if let Some(cg) = &cargo_graph {
            tx.execute("DELETE FROM edges WHERE edge_kind = 'crate_dep'", [])
                .map_err(|e| format!("clear crate_dep edges: {e}"))?;
            for e in &cg.edges {
                ins_edge
                    .execute(params![
                        e.src_type,
                        e.src_id,
                        e.dst_type,
                        e.dst_id,
                        e.edge_kind,
                        e.file_path,
                        e.line as i64
                    ])
                    .map_err(|err| format!("insert crate_dep: {err}"))?;
            }
        }
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let repo_str = repo_root.to_string_lossy().to_string();

    set_meta(&tx, "repo_root", &repo_str)?;
    set_meta(&tx, "last_indexed_unix_ms", &now_ms.to_string())?;
    set_meta(&tx, "last_extract_ms", &elapsed_ms.to_string())?;
    if let Some(cg) = &cargo_graph {
        set_meta(&tx, "cargo_crates", &cg.crate_count.to_string())?;
    }

    let total_files: usize = tx
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let total_loc: usize = tx
        .query_row("SELECT COALESCE(SUM(loc), 0) FROM files", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap_or(0) as usize;
    let total_symbols: usize = tx
        .query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let total_edges: usize = tx
        .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let total_spec_rules: usize = tx
        .query_row("SELECT COUNT(*) FROM spec_rules", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0) as usize;
    let cargo_crates: usize = tx
        .query_row(
            "SELECT value FROM meta WHERE key = 'cargo_crates'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    tx.commit().map_err(|e| format!("commit: {e}"))?;

    // Refresh vector space when full extract ran, files changed/deleted, or `file_vecs` is missing.
    let vec_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM file_vecs", [], |r| r.get(0))
        .unwrap_or(0);
    if !incremental || indexed_files > 0 || !removed_paths.is_empty() || (total_files > 0 && vec_count == 0) {
        let _ = vectors::rebuild_vectors(conn)?;
    }

    let final_elapsed_ms = started.elapsed().as_millis() as u64;
    let _ = set_meta(conn, "last_extract_ms", &final_elapsed_ms.to_string());

    Ok(ExtractStats {
        mode: if incremental {
            "incremental".to_string()
        } else {
            "full".to_string()
        },
        repo_root: repo_str,
        db_path: db_path.to_string_lossy().to_string(),
        scanned_files,
        indexed_files,
        skipped_files,
        removed_files: removed_paths.len(),
        total_files,
        total_loc,
        total_symbols,
        total_edges,
        total_spec_rules,
        cargo_crates,
        elapsed_ms: final_elapsed_ms,
    })
}

fn delete_file_rows(conn: &Connection, rel_path: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM fts_symbols WHERE file_path = ?1", [rel_path])?;
    conn.execute("DELETE FROM fts_files WHERE path = ?1", [rel_path])?;
    conn.execute("DELETE FROM file_vecs WHERE path = ?1", [rel_path])?;
    conn.execute("DELETE FROM symbols WHERE file_path = ?1", [rel_path])?;
    conn.execute(
        "DELETE FROM edges WHERE file_path = ?1 AND edge_kind != 'crate_dep'",
        [rel_path],
    )?;
    conn.execute("DELETE FROM spec_rules WHERE file_path = ?1", [rel_path])?;
    conn.execute("DELETE FROM files WHERE path = ?1", [rel_path])?;
    Ok(())
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| format!("set meta {key}: {e}"))?;
    Ok(())
}
