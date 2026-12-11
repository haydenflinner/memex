//! Multi-language deterministic extractor coordinator and shared helpers.

pub mod lina;
pub mod rust;
pub mod spec;
pub mod ts;
pub mod walk;

use crate::types::{EdgeRecord, FileExtraction, SymbolRecord};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Extract tracey requirement markers (`r[impl id]` / `r[verify id]`) from a single line.
pub fn extract_tracey_markers(line: &str) -> Vec<(String, String)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"\br\[(impl|verify)\s+([A-Za-z0-9_.\-]+(?:\s+[A-Za-z0-9_.\-]+)*)\]").unwrap()
    });
    let mut out = Vec::new();
    for caps in re.captures_iter(line) {
        let kind = caps[1].to_string();
        for id in caps[2].split_whitespace() {
            if id.contains('.') || id.len() >= 3 {
                out.push((kind.clone(), id.to_string()));
            }
        }
    }
    out
}

pub fn make_symbol_id(
    rel_path: &str,
    kind: &str,
    name: &str,
    line: usize,
    seen: &mut HashSet<String>,
) -> String {
    let base = format!("{rel_path}::{kind}::{name}");
    if seen.insert(base.clone()) {
        base
    } else {
        let with_line = format!("{base}@{line}");
        seen.insert(with_line.clone());
        with_line
    }
}

pub fn push_doc_line(buf: &mut Vec<String>, raw: &str) {
    let t = raw.trim();
    if !t.is_empty() && buf.len() < 4 {
        buf.push(t.to_string());
    }
}

pub fn trim_doc(buf: &[String]) -> String {
    let joined = buf.join(" ");
    if joined.len() <= 240 {
        joined
    } else {
        let mut s: String = joined.chars().take(237).collect();
        s.push_str("...");
        s
    }
}

/// Resolve a relative import path (`../foo/bar`) against `dir` (`host/web/src/app`).
pub fn resolve_relative_path(dir: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Dispatch extraction for any supported file language.
pub fn extract_file(
    rel_path: &str,
    lang: &str,
    content: &str,
    all_files: &HashSet<String>,
    stem_index: &HashMap<String, Vec<String>>,
    crate_roots: &HashMap<String, String>,
) -> FileExtraction {
    match lang {
        "rust" => rust::extract_rust(rel_path, content, all_files, crate_roots),
        "lina" | "memex" | "mimas" | "lit" => lina::extract_mimas_or_lit(rel_path, lang, content, all_files, stem_index),
        "ts" | "tsx" | "js" | "svelte" => {
            ts::extract_ts_js_svelte(rel_path, lang, content, all_files, stem_index)
        }
        "typst" => spec::extract_spec_rules_from_text(rel_path, content),
        _ => extract_other(rel_path, lang, content),
    }
}

fn extract_other(rel_path: &str, lang: &str, content: &str) -> FileExtraction {
    static PY_DEF: OnceLock<Regex> = OnceLock::new();
    static MD_HEAD: OnceLock<Regex> = OnceLock::new();
    static SH_FN: OnceLock<Regex> = OnceLock::new();
    static TOML_NAME: OnceLock<Regex> = OnceLock::new();

    let py_def = PY_DEF.get_or_init(|| Regex::new(r"^\s*(def|class)\s+([A-Za-z_][A-Za-z0-9_]*)").unwrap());
    let md_head = MD_HEAD.get_or_init(|| Regex::new(r"^#{1,3}\s+(.+?)\s*$").unwrap());
    let sh_fn = SH_FN.get_or_init(|| Regex::new(r"^\s*(?:function\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*\(\)\s*\{").unwrap());
    let toml_name = TOML_NAME.get_or_init(|| Regex::new(r#"^\s*name\s*=\s*"([^"]+)""#).unwrap());

    let mut out = FileExtraction::default();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut summary_lines: Vec<String> = Vec::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        for (kind, rule_id) in extract_tracey_markers(raw_line) {
            out.edges.push(EdgeRecord {
                src_type: "file".to_string(),
                src_id: rel_path.to_string(),
                dst_type: "spec_rule".to_string(),
                dst_id: rule_id,
                edge_kind: if kind == "verify" {
                    "spec_verify".to_string()
                } else {
                    "spec_impl".to_string()
                },
                file_path: rel_path.to_string(),
                line: line_no,
            });
        }
        match lang {
            "python" => {
                if let Some(caps) = py_def.captures(raw_line) {
                    let kind = if &caps[1] == "def" { "fn" } else { "class" };
                    let name = caps[2].to_string();
                    let sym_id = make_symbol_id(rel_path, kind, &name, line_no, &mut seen_ids);
                    out.symbols.push(SymbolRecord {
                        id: sym_id,
                        file_path: rel_path.to_string(),
                        name: name.clone(),
                        kind: kind.to_string(),
                        line: line_no,
                        signature: trimmed.chars().take(160).collect(),
                        doc: String::new(),
                        lang: lang.to_string(),
                        is_pub: !name.starts_with('_'),
                    });
                }
            }
            "markdown" => {
                if let Some(caps) = md_head.captures(trimmed) {
                    let h = caps[1].trim().to_string();
                    out.headings.push(h.clone());
                    if out.headings.len() <= 8 {
                        let sym_id = make_symbol_id(rel_path, "heading", &h, line_no, &mut seen_ids);
                        out.symbols.push(SymbolRecord {
                            id: sym_id,
                            file_path: rel_path.to_string(),
                            name: h,
                            kind: "heading".to_string(),
                            line: line_no,
                            signature: trimmed.chars().take(160).collect(),
                            doc: String::new(),
                            lang: lang.to_string(),
                            is_pub: true,
                        });
                    }
                } else if summary_lines.len() < 2 && !trimmed.is_empty() && !trimmed.starts_with("```") {
                    push_doc_line(&mut summary_lines, trimmed);
                }
            }
            "shell" => {
                if let Some(caps) = sh_fn.captures(raw_line) {
                    let name = caps[1].to_string();
                    let sym_id = make_symbol_id(rel_path, "fn", &name, line_no, &mut seen_ids);
                    out.symbols.push(SymbolRecord {
                        id: sym_id,
                        file_path: rel_path.to_string(),
                        name,
                        kind: "fn".to_string(),
                        line: line_no,
                        signature: trimmed.chars().take(160).collect(),
                        doc: String::new(),
                        lang: lang.to_string(),
                        is_pub: true,
                    });
                }
            }
            "toml" => {
                if rel_path.ends_with("Cargo.toml") {
                    if let Some(caps) = toml_name.captures(raw_line) {
                        let name = caps[1].to_string();
                        let sym_id = make_symbol_id(rel_path, "crate", &name, line_no, &mut seen_ids);
                        out.symbols.push(SymbolRecord {
                            id: sym_id,
                            file_path: rel_path.to_string(),
                            name,
                            kind: "crate".to_string(),
                            line: line_no,
                            signature: trimmed.to_string(),
                            doc: String::new(),
                            lang: lang.to_string(),
                            is_pub: true,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    out.summary = trim_doc(&summary_lines);
    out
}
