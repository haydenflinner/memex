//! Rust symbol, import/module edge, `r[impl]`/`r[verify]`, and `cargo metadata` crate graph extractor.

use crate::extract::{extract_tracey_markers, make_symbol_id, push_doc_line, trim_doc};
use crate::types::{EdgeRecord, FileExtraction, SymbolRecord};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

struct RustRegexes {
    item_fn: Regex,
    item_type: Regex,
    item_impl: Regex,
    item_impl_trait: Regex,
    item_mod: Regex,
    item_const: Regex,
    item_macro: Regex,
    use_stmt: Regex,
}

fn rx() -> &'static RustRegexes {
    static RX: OnceLock<RustRegexes> = OnceLock::new();
    RX.get_or_init(|| RustRegexes {
        item_fn: Regex::new(
            r"^\s*(pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+\x22[^\x22]+\x22\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)",
        )
        .unwrap(),
        item_type: Regex::new(
            r"^\s*(pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?(struct|enum|trait|type|union)\s+([A-Za-z_][A-Za-z0-9_]*)",
        )
        .unwrap(),
        item_impl_trait: Regex::new(
            r"^\s*(?:unsafe\s+)?impl(?:<[^>]*>)?\s+([A-Za-z_][A-Za-z0-9_:]*)(?:<[^>]*>)?\s+for\s+([A-Za-z_][A-Za-z0-9_:]*)",
        )
        .unwrap(),
        item_impl: Regex::new(
            r"^\s*(?:unsafe\s+)?impl(?:<[^>]*>)?\s+([A-Za-z_][A-Za-z0-9_:]*)",
        )
        .unwrap(),
        item_mod: Regex::new(
            r"^\s*(pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*([;{])",
        )
        .unwrap(),
        item_const: Regex::new(
            r"^\s*(pub(?:\([^)]*\))?\s+)?(const|static)\s+([A-Z_][A-Z0-9_]*)\s*:",
        )
        .unwrap(),
        item_macro: Regex::new(r"^\s*macro_rules!\s+([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
        use_stmt: Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?use\s+([^;]+);").unwrap(),
    })
}

pub fn extract_rust(
    rel_path: &str,
    content: &str,
    all_files: &HashSet<String>,
    crate_roots: &HashMap<String, String>,
) -> FileExtraction {
    let r = rx();
    let mut out = FileExtraction::default();
    let mut pending_doc: Vec<String> = Vec::new();
    let mut module_doc: Vec<String> = Vec::new();
    let mut pending_tracey: Vec<(String, String, usize)> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    let dir = Path::new(rel_path)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();

        // Collect module-level doc comments (`//!`) for file summary.
        if let Some(rest) = trimmed.strip_prefix("//!") {
            if module_doc.len() < 4 {
                push_doc_line(&mut module_doc, rest);
            }
        }

        // Extract tracey `r[impl ...]` / `r[verify ...]` markers anywhere on line.
        let markers = extract_tracey_markers(raw_line);
        if !markers.is_empty() {
            for (kind, rule_id) in markers {
                let edge_kind = if kind == "verify" {
                    "spec_verify"
                } else {
                    "spec_impl"
                };
                out.edges.push(EdgeRecord {
                    src_type: "file".to_string(),
                    src_id: rel_path.to_string(),
                    dst_type: "spec_rule".to_string(),
                    dst_id: rule_id.clone(),
                    edge_kind: edge_kind.to_string(),
                    file_path: rel_path.to_string(),
                    line: line_no,
                });
                pending_tracey.push((edge_kind.to_string(), rule_id, line_no));
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("///") {
            push_doc_line(&mut pending_doc, rest);
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("#[") {
            if trimmed.is_empty() {
                pending_doc.clear();
                pending_tracey.clear();
            }
            continue;
        }

        // `use ...;`
        if let Some(caps) = r.use_stmt.captures(raw_line) {
            let path_expr = caps[1].trim();
            extract_rust_use_edges(rel_path, &dir, path_expr, line_no, all_files, crate_roots, &mut out.edges);
            pending_doc.clear();
            pending_tracey.clear();
            continue;
        }

        // `mod foo;` or `mod foo {`
        if let Some(caps) = r.item_mod.captures(raw_line) {
            let is_pub = caps.get(1).is_some();
            let name = caps[2].to_string();
            let punct = &caps[3];
            let sym_id = make_symbol_id(rel_path, "mod", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id.clone(),
                file_path: rel_path.to_string(),
                name: name.clone(),
                kind: "mod".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: "rust".to_string(),
                is_pub,
            });
            if punct == ";" {
                if let Some(target) = resolve_rust_mod(rel_path, &dir, &name, all_files) {
                    out.edges.push(EdgeRecord {
                        src_type: "file".to_string(),
                        src_id: rel_path.to_string(),
                        dst_type: "file".to_string(),
                        dst_id: target,
                        edge_kind: "imports".to_string(),
                        file_path: rel_path.to_string(),
                        line: line_no,
                    });
                }
            }
            attach_pending_tracey(&sym_id, rel_path, &mut pending_tracey, &mut out.edges);
            pending_doc.clear();
            continue;
        }

        // `fn`
        if let Some(caps) = r.item_fn.captures(raw_line) {
            let is_pub = caps.get(1).is_some();
            let name = caps[2].to_string();
            let sym_id = make_symbol_id(rel_path, "fn", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id.clone(),
                file_path: rel_path.to_string(),
                name,
                kind: "fn".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: "rust".to_string(),
                is_pub,
            });
            attach_pending_tracey(&sym_id, rel_path, &mut pending_tracey, &mut out.edges);
            pending_doc.clear();
            continue;
        }

        // `struct` / `enum` / `trait` / `type` / `union`
        if let Some(caps) = r.item_type.captures(raw_line) {
            let is_pub = caps.get(1).is_some();
            let kind = caps[2].to_string();
            let name = caps[3].to_string();
            let sym_id = make_symbol_id(rel_path, &kind, &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id.clone(),
                file_path: rel_path.to_string(),
                name,
                kind,
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: "rust".to_string(),
                is_pub,
            });
            attach_pending_tracey(&sym_id, rel_path, &mut pending_tracey, &mut out.edges);
            pending_doc.clear();
            continue;
        }

        // `impl Trait for Type`
        if let Some(caps) = r.item_impl_trait.captures(raw_line) {
            let trait_name = caps[1].to_string();
            let for_type = caps[2].to_string();
            let label = format!("{trait_name} for {for_type}");
            let sym_id = make_symbol_id(rel_path, "impl", &label, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id.clone(),
                file_path: rel_path.to_string(),
                name: for_type.clone(),
                kind: "impl".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: "rust".to_string(),
                is_pub: false,
            });
            out.edges.push(EdgeRecord {
                src_type: "symbol".to_string(),
                src_id: sym_id.clone(),
                dst_type: "symbol_name".to_string(),
                dst_id: trait_name,
                edge_kind: "impl_trait".to_string(),
                file_path: rel_path.to_string(),
                line: line_no,
            });
            attach_pending_tracey(&sym_id, rel_path, &mut pending_tracey, &mut out.edges);
            pending_doc.clear();
            continue;
        }

        // `impl Type`
        if let Some(caps) = r.item_impl.captures(raw_line) {
            let target = caps[1].to_string();
            let sym_id = make_symbol_id(rel_path, "impl", &target, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id.clone(),
                file_path: rel_path.to_string(),
                name: target,
                kind: "impl".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: "rust".to_string(),
                is_pub: false,
            });
            attach_pending_tracey(&sym_id, rel_path, &mut pending_tracey, &mut out.edges);
            pending_doc.clear();
            continue;
        }

        // `const` / `static` (only top-level or pub)
        if !raw_line.starts_with("        ") {
            if let Some(caps) = r.item_const.captures(raw_line) {
                let is_pub = caps.get(1).is_some();
                let kind = caps[2].to_string();
                let name = caps[3].to_string();
                let sym_id = make_symbol_id(rel_path, &kind, &name, line_no, &mut seen_ids);
                out.symbols.push(SymbolRecord {
                    id: sym_id,
                    file_path: rel_path.to_string(),
                    name,
                    kind,
                    line: line_no,
                    signature: trimmed.chars().take(180).collect(),
                    doc: trim_doc(&pending_doc),
                    lang: "rust".to_string(),
                    is_pub,
                });
                pending_doc.clear();
                continue;
            }
        }

        // `macro_rules!`
        if let Some(caps) = r.item_macro.captures(raw_line) {
            let name = caps[1].to_string();
            let sym_id = make_symbol_id(rel_path, "macro", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "macro".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: "rust".to_string(),
                is_pub: true,
            });
            pending_doc.clear();
            continue;
        }

        pending_doc.clear();
        pending_tracey.clear();
    }

    out.summary = trim_doc(&module_doc);
    out
}

fn attach_pending_tracey(
    sym_id: &str,
    rel_path: &str,
    pending: &mut Vec<(String, String, usize)>,
    edges: &mut Vec<EdgeRecord>,
) {
    for (edge_kind, rule_id, line_no) in pending.drain(..) {
        edges.push(EdgeRecord {
            src_type: "symbol".to_string(),
            src_id: sym_id.to_string(),
            dst_type: "spec_rule".to_string(),
            dst_id: rule_id,
            edge_kind,
            file_path: rel_path.to_string(),
            line: line_no,
        });
    }
}

fn resolve_rust_mod(
    rel_path: &str,
    dir: &str,
    mod_name: &str,
    all_files: &HashSet<String>,
) -> Option<String> {
    let stem = Path::new(rel_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut candidates = Vec::new();
    if stem == "lib" || stem == "main" || stem == "mod" {
        candidates.push(join_rel(dir, &format!("{mod_name}.rs")));
        candidates.push(join_rel(dir, &format!("{mod_name}/mod.rs")));
    } else {
        candidates.push(join_rel(dir, &format!("{stem}/{mod_name}.rs")));
        candidates.push(join_rel(dir, &format!("{stem}/{mod_name}/mod.rs")));
        candidates.push(join_rel(dir, &format!("{mod_name}.rs")));
    }
    candidates.into_iter().find(|c| all_files.contains(c))
}

fn extract_rust_use_edges(
    rel_path: &str,
    dir: &str,
    path_expr: &str,
    line_no: usize,
    all_files: &HashSet<String>,
    crate_roots: &HashMap<String, String>,
    edges: &mut Vec<EdgeRecord>,
) {
    let cleaned = path_expr.trim().trim_start_matches("::");
    let segments: Vec<&str> = cleaned.split("::").collect();
    if segments.is_empty() {
        return;
    }
    let first = segments[0].trim();
    if first == "crate" {
        if let Some(crate_src_dir) = find_crate_src_dir(rel_path) {
            if let Some(second) = segments.get(1) {
                let seg = second
                    .trim()
                    .trim_matches(|c| c == '{' || c == '}' || c == '*')
                    .split('{')
                    .next()
                    .unwrap_or("")
                    .trim();
                if !seg.is_empty() {
                    let c1 = format!("{crate_src_dir}/{seg}.rs");
                    let c2 = format!("{crate_src_dir}/{seg}/mod.rs");
                    let target = if all_files.contains(&c1) {
                        Some(c1)
                    } else if all_files.contains(&c2) {
                        Some(c2)
                    } else {
                        None
                    };
                    if let Some(dst) = target {
                        if dst != rel_path {
                            edges.push(EdgeRecord {
                                src_type: "file".to_string(),
                                src_id: rel_path.to_string(),
                                dst_type: "file".to_string(),
                                dst_id: dst,
                                edge_kind: "imports".to_string(),
                                file_path: rel_path.to_string(),
                                line: line_no,
                            });
                        }
                    }
                }
            }
        }
    } else if first == "super" {
        let parent_dir = Path::new(dir)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if let Some(second) = segments.get(1) {
            let seg = second.trim().split('{').next().unwrap_or("").trim();
            if !seg.is_empty() {
                let c1 = join_rel(&parent_dir, &format!("{seg}.rs"));
                let c2 = join_rel(&parent_dir, &format!("{seg}/mod.rs"));
                if let Some(dst) = [c1, c2].into_iter().find(|c| all_files.contains(c)) {
                    if dst != rel_path {
                        edges.push(EdgeRecord {
                            src_type: "file".to_string(),
                            src_id: rel_path.to_string(),
                            dst_type: "file".to_string(),
                            dst_id: dst,
                            edge_kind: "imports".to_string(),
                            file_path: rel_path.to_string(),
                            line: line_no,
                        });
                    }
                }
            }
        }
    } else if first == "self" {
        if let Some(second) = segments.get(1) {
            let seg = second.trim().split('{').next().unwrap_or("").trim();
            if let Some(dst) = resolve_rust_mod(rel_path, dir, seg, all_files) {
                if dst != rel_path {
                    edges.push(EdgeRecord {
                        src_type: "file".to_string(),
                        src_id: rel_path.to_string(),
                        dst_type: "file".to_string(),
                        dst_id: dst,
                        edge_kind: "imports".to_string(),
                        file_path: rel_path.to_string(),
                        line: line_no,
                    });
                }
            }
        }
    } else if let Some(target_lib) = crate_roots.get(first) {
        if target_lib != rel_path {
            edges.push(EdgeRecord {
                src_type: "file".to_string(),
                src_id: rel_path.to_string(),
                dst_type: "file".to_string(),
                dst_id: target_lib.clone(),
                edge_kind: "imports".to_string(),
                file_path: rel_path.to_string(),
                line: line_no,
            });
        }
    }
}

fn find_crate_src_dir(rel_path: &str) -> Option<String> {
    if let Some(idx) = rel_path.rfind("/src/") {
        Some(rel_path[..idx + 4].to_string())
    } else if rel_path.starts_with("src/") {
        Some("src".to_string())
    } else {
        None
    }
}

fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

#[derive(Debug, Clone, Default)]
pub struct CargoGraph {
    /// Map of normalized rust crate identifier (`foo_bar`) -> repo-relative `src/lib.rs` (or `src/main.rs`).
    pub crate_roots: HashMap<String, String>,
    /// Workspace crate dependency edges (`crate_dep`).
    pub edges: Vec<EdgeRecord>,
    /// Crate count discovered.
    pub crate_count: usize,
}

/// Run `cargo metadata --no-deps --format-version 1` for the repo root (and `mimas/Cargo.toml`
/// when present) to build exact workspace crate dependency edges.
pub fn extract_cargo_graph(repo_root: &Path) -> CargoGraph {
    let mut graph = CargoGraph::default();
    let mut manifests = Vec::new();
    if repo_root.join("Cargo.toml").is_file() {
        manifests.push(repo_root.join("Cargo.toml"));
    }
    if repo_root.join("lina/Cargo.toml").is_file() {
        manifests.push(repo_root.join("lina/Cargo.toml"));
    }

    let mut pkg_name_to_root: HashMap<String, String> = HashMap::new();
    let mut raw_deps: Vec<(String, String, String)> = Vec::new();

    for manifest in manifests {
        let output = match Command::new("cargo")
            .arg("metadata")
            .arg("--no-deps")
            .arg("--format-version")
            .arg("1")
            .arg("--manifest-path")
            .arg(&manifest)
            .output()
        {
            Ok(o) if o.status.success() => o,
            _ => continue,
        };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
            continue;
        };
        let Some(packages) = json.get("packages").and_then(|v| v.as_array()) else {
            continue;
        };
        for pkg in packages {
            let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(manifest_path) = pkg.get("manifest_path").and_then(|v| v.as_str()) else {
                continue;
            };
            let mp = Path::new(manifest_path);
            let rel_manifest = match mp.strip_prefix(repo_root) {
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            // Prefer lib target src_path, else first bin target, else Cargo.toml.
            let mut root_file = rel_manifest.clone();
            if let Some(targets) = pkg.get("targets").and_then(|v| v.as_array()) {
                let mut picked = None;
                for t in targets {
                    let is_lib = t
                        .get("kind")
                        .and_then(|k| k.as_array())
                        .map(|arr| {
                            arr.iter().any(|x| {
                                matches!(x.as_str(), Some("lib" | "rlib" | "cdylib" | "proc-macro"))
                            })
                        })
                        .unwrap_or(false);
                    if is_lib {
                        picked = t.get("src_path").and_then(|s| s.as_str());
                        break;
                    }
                }
                if picked.is_none() {
                    picked = targets
                        .first()
                        .and_then(|t| t.get("src_path").and_then(|s| s.as_str()));
                }
                if let Some(sp) = picked {
                    if let Ok(rel) = Path::new(sp).strip_prefix(repo_root) {
                        root_file = rel.to_string_lossy().replace('\\', "/");
                    }
                }
            }
            let ident = name.replace('-', "_");
            graph.crate_roots.insert(ident, root_file.clone());
            pkg_name_to_root.insert(name.to_string(), root_file.clone());
            graph.crate_count += 1;

            if let Some(deps) = pkg.get("dependencies").and_then(|v| v.as_array()) {
                for d in deps {
                    // Only track workspace / local path dependencies.
                    if d.get("path").is_none() {
                        continue;
                    }
                    if let Some(dep_name) = d.get("name").and_then(|v| v.as_str()) {
                        raw_deps.push((root_file.clone(), dep_name.to_string(), rel_manifest.clone()));
                    }
                }
            }
        }
    }

    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (src_root, dep_name, manifest_file) in raw_deps {
        if let Some(dst_root) = pkg_name_to_root.get(&dep_name) {
            if src_root != *dst_root && seen.insert((src_root.clone(), dst_root.clone())) {
                graph.edges.push(EdgeRecord {
                    src_type: "file".to_string(),
                    src_id: src_root,
                    dst_type: "file".to_string(),
                    dst_id: dst_root.clone(),
                    edge_kind: "crate_dep".to_string(),
                    file_path: manifest_file,
                    line: 1,
                });
            }
        }
    }
    graph
}
