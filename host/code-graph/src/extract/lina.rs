//! Mimas (`.lina`, `.mim`) and Nina literate page (`.memex`) extractor.
//!
//! Extracts `fn`, `multi fn`, `method`, `struct`, `enum`, `impl`, `notation`, `subscript`,
//! `const`, top-level `let`, `use`/`import`, `check` assertions, `data` tables, `.memex` card
//! headings, `#m.*` bindings, `[[wikilinks]]`, `#r(...)` spec rules, and `r[impl]`/`r[verify]`.

use crate::extract::spec::extract_spec_rules_from_text;
use crate::extract::{extract_tracey_markers, make_symbol_id, push_doc_line, trim_doc};
use crate::types::{EdgeRecord, FileExtraction, SymbolRecord};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

struct MimasRegexes {
    item_fn: Regex,
    item_struct: Regex,
    item_enum: Regex,
    item_impl: Regex,
    item_notation: Regex,
    item_subscript: Regex,
    item_const: Regex,
    item_let: Regex,
    item_check: Regex,
    use_quoted: Regex,
    use_ident: Regex,
    import_stmt: Regex,
    lit_heading: Regex,
    md_heading: Regex,
    m_binding: Regex,
    wikilink: Regex,
}

fn rx() -> &'static MimasRegexes {
    static RX: OnceLock<MimasRegexes> = OnceLock::new();
    RX.get_or_init(|| MimasRegexes {
        item_fn: Regex::new(
            r"^\s*(pub\s+)?(?:(?:multi|live|pure|async)\s+)*(?:fn|method)\s+([A-Za-z_][A-Za-z0-9_]*)",
        )
        .unwrap(),
        item_struct: Regex::new(r"^\s*(pub\s+)?struct\s+([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
        item_enum: Regex::new(r"^\s*(pub\s+)?enum\s+([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
        item_impl: Regex::new(r"^\s*impl\s+([A-Za-z_][A-Za-z0-9_:]*)").unwrap(),
        item_notation: Regex::new(
            r"^\s*(pub\s+)?notation\s+([A-Za-z_][A-Za-z0-9_]*|\x22[^\x22]+\x22)",
        )
        .unwrap(),
        item_subscript: Regex::new(
            r"^\s*(pub\s+)?subscript\s+([A-Za-z_][A-Za-z0-9_]*)\s*[(\[<]",
        )
        .unwrap(),
        item_const: Regex::new(r"^(pub\s+)?const\s+([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
        item_let: Regex::new(r"^(pub\s+)?let\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
        item_check: Regex::new(r"^\s*check\s+(.+)$").unwrap(),
        use_quoted: Regex::new(r#"^\s*use\s+"([^"]+)""#).unwrap(),
        use_ident: Regex::new(r"^\s*use\s+([A-Za-z_][A-Za-z0-9_:]*)").unwrap(),
        import_stmt: Regex::new(r#"^\s*import\s+"([^"]+)"|^\s*import\s+([A-Za-z_][A-Za-z0-9_.:/]*)"#)
            .unwrap(),
        lit_heading: Regex::new(r"^=+\s+(.+?)\s*$").unwrap(),
        md_heading: Regex::new(r"^#{1,4}\s+(.+?)\s*$").unwrap(),
        m_binding: Regex::new(r"#m\.([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
        wikilink: Regex::new(r"\[\[([^\[\]|#]+)(?:[#|][^\[\]]*)?\]\]").unwrap(),
    })
}

pub fn extract_mimas_or_lit(
    rel_path: &str,
    lang: &str,
    content: &str,
    all_files: &HashSet<String>,
    stem_index: &HashMap<String, Vec<String>>,
) -> FileExtraction {
    let r = rx();
    let mut out = FileExtraction::default();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let is_lit = lang == "memex" || lang == "lit";

    // Also harvest `#r(...)` spec rules if this `.memex` file declares any (e.g. spec chapters in `.memex`).
    if is_lit && content.contains("#r(") {
        let spec_ext = extract_spec_rules_from_text(rel_path, content);
        out.spec_rules.extend(spec_ext.spec_rules);
        out.edges.extend(spec_ext.edges);
        out.symbols.extend(spec_ext.symbols);
    }

    let dir = Path::new(rel_path)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BlockMode {
        Prose,
        Mimas,
        DataHeader,
        DataBody,
        OtherFence,
    }

    let mut mode = if is_lit {
        BlockMode::Prose
    } else {
        BlockMode::Mimas
    };
    let mut pending_doc: Vec<String> = Vec::new();
    let mut summary_lines: Vec<String> = Vec::new();
    let mut seen_bindings: HashSet<String> = HashSet::new();
    let mut seen_wikilinks: HashSet<String> = HashSet::new();
    let mut check_idx = 0usize;

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();

        // Tracey `r[impl ...]` / `r[verify ...]` markers anywhere.
        for (kind, rule_id) in extract_tracey_markers(raw_line) {
            let edge_kind = if kind == "verify" {
                "spec_verify"
            } else {
                "spec_impl"
            };
            out.edges.push(EdgeRecord {
                src_type: "file".to_string(),
                src_id: rel_path.to_string(),
                dst_type: "spec_rule".to_string(),
                dst_id: rule_id,
                edge_kind: edge_kind.to_string(),
                file_path: rel_path.to_string(),
                line: line_no,
            });
        }

        // Fence transitions inside `.memex` files.
        if is_lit && trimmed.starts_with("```") {
            let tag = trimmed.trim_start_matches('`').trim().to_ascii_lowercase();
            if mode != BlockMode::Prose {
                mode = BlockMode::Prose;
                pending_doc.clear();
            } else if tag == "lina" || tag == "mimas" || tag == "mim" || tag == "code" || tag == "goose" {
                mode = BlockMode::Mimas;
                pending_doc.clear();
            } else if tag == "data" {
                mode = BlockMode::DataHeader;
                pending_doc.clear();
            } else {
                mode = BlockMode::OtherFence;
                pending_doc.clear();
            }
            continue;
        }

        match mode {
            BlockMode::DataHeader => {
                if !trimmed.is_empty() {
                    let table_name = trimmed.split_whitespace().next().unwrap_or(trimmed).to_string();
                    let sym_id = make_symbol_id(rel_path, "data_table", &table_name, line_no, &mut seen_ids);
                    out.symbols.push(SymbolRecord {
                        id: sym_id,
                        file_path: rel_path.to_string(),
                        name: table_name,
                        kind: "data_table".to_string(),
                        line: line_no,
                        signature: format!("data {trimmed}"),
                        doc: String::new(),
                        lang: lang.to_string(),
                        is_pub: true,
                    });
                    mode = BlockMode::DataBody;
                }
                continue;
            }
            BlockMode::DataBody | BlockMode::OtherFence => {
                continue;
            }
            BlockMode::Prose => {
                // Headings (`= Title`, `== Section`, `# Heading`)
                if let Some(caps) = r.lit_heading.captures(trimmed) {
                    let heading = caps[1].trim().to_string();
                    out.headings.push(heading.clone());
                    let sym_id = make_symbol_id(rel_path, "heading", &heading, line_no, &mut seen_ids);
                    out.symbols.push(SymbolRecord {
                        id: sym_id,
                        file_path: rel_path.to_string(),
                        name: heading.clone(),
                        kind: "heading".to_string(),
                        line: line_no,
                        signature: trimmed.chars().take(160).collect(),
                        doc: String::new(),
                        lang: lang.to_string(),
                        is_pub: true,
                    });
                } else if let Some(caps) = r.md_heading.captures(trimmed) {
                    let heading = caps[1].trim().to_string();
                    if !heading.starts_with("align(") && !heading.starts_with("text(") {
                        out.headings.push(heading);
                    }
                } else if summary_lines.len() < 3
                    && !trimmed.is_empty()
                    && !trimmed.starts_with('#')
                    && !trimmed.starts_with('<')
                    && !trimmed.starts_with("---")
                {
                    push_doc_line(&mut summary_lines, trimmed);
                }

                // `#m.ident` live Typst bindings
                for caps in r.m_binding.captures_iter(raw_line) {
                    let ident = caps[1].to_string();
                    if seen_bindings.insert(ident.clone()) {
                        out.edges.push(EdgeRecord {
                            src_type: "file".to_string(),
                            src_id: rel_path.to_string(),
                            dst_type: "symbol_name".to_string(),
                            dst_id: ident,
                            edge_kind: "mimas_binding".to_string(),
                            file_path: rel_path.to_string(),
                            line: line_no,
                        });
                    }
                }

                // `[[wikilinks]]`
                for caps in r.wikilink.captures_iter(raw_line) {
                    let target_raw = caps[1].trim();
                    if target_raw.is_empty() || !seen_wikilinks.insert(target_raw.to_string()) {
                        continue;
                    }
                    let (dst_type, dst_id) =
                        resolve_mimas_or_lit_target(&dir, target_raw, all_files, stem_index);
                    out.edges.push(EdgeRecord {
                        src_type: "file".to_string(),
                        src_id: rel_path.to_string(),
                        dst_type,
                        dst_id,
                        edge_kind: "wikilink".to_string(),
                        file_path: rel_path.to_string(),
                        line: line_no,
                    });
                }
                continue;
            }
            BlockMode::Mimas => {}
        }

        // Inside Mimas code (either `.lina`/`.mim` file or ` ```mimas ` card in `.memex`).
        if let Some(rest) = trimmed.strip_prefix("///").or_else(|| trimmed.strip_prefix("//")) {
            push_doc_line(&mut pending_doc, rest);
            if !is_lit && summary_lines.len() < 3 && line_no <= 12 {
                push_doc_line(&mut summary_lines, rest);
            }
            continue;
        }
        if trimmed.is_empty() {
            pending_doc.clear();
            continue;
        }

        // `use "name"` or `use ident` or `import ...`
        if let Some(caps) = r.use_quoted.captures(raw_line) {
            let target_raw = caps[1].trim();
            let (dst_type, dst_id) =
                resolve_mimas_or_lit_target(&dir, target_raw, all_files, stem_index);
            if dst_id != rel_path {
                out.edges.push(EdgeRecord {
                    src_type: "file".to_string(),
                    src_id: rel_path.to_string(),
                    dst_type,
                    dst_id,
                    edge_kind: "imports".to_string(),
                    file_path: rel_path.to_string(),
                    line: line_no,
                });
            }
            pending_doc.clear();
            continue;
        }
        if let Some(caps) = r.use_ident.captures(raw_line) {
            let target_raw = caps[1].trim();
            let (dst_type, dst_id) =
                resolve_mimas_or_lit_target(&dir, target_raw, all_files, stem_index);
            if dst_id != rel_path {
                out.edges.push(EdgeRecord {
                    src_type: "file".to_string(),
                    src_id: rel_path.to_string(),
                    dst_type,
                    dst_id,
                    edge_kind: "imports".to_string(),
                    file_path: rel_path.to_string(),
                    line: line_no,
                });
            }
            pending_doc.clear();
            continue;
        }
        if let Some(caps) = r.import_stmt.captures(raw_line) {
            let target_raw = caps
                .get(1)
                .or_else(|| caps.get(2))
                .map(|m| m.as_str().trim())
                .unwrap_or("");
            if !target_raw.is_empty() {
                let (dst_type, dst_id) =
                    resolve_mimas_or_lit_target(&dir, target_raw, all_files, stem_index);
                if dst_id != rel_path {
                    out.edges.push(EdgeRecord {
                        src_type: "file".to_string(),
                        src_id: rel_path.to_string(),
                        dst_type,
                        dst_id,
                        edge_kind: "imports".to_string(),
                        file_path: rel_path.to_string(),
                        line: line_no,
                    });
                }
            }
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_fn.captures(raw_line) {
            let is_pub = caps.get(1).is_some() || !raw_line.starts_with(' ');
            let name = caps[2].to_string();
            let sym_id = make_symbol_id(rel_path, "fn", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "fn".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub,
            });
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_struct.captures(raw_line) {
            let is_pub = caps.get(1).is_some() || !raw_line.starts_with(' ');
            let name = caps[2].to_string();
            let sym_id = make_symbol_id(rel_path, "struct", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "struct".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub,
            });
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_enum.captures(raw_line) {
            let is_pub = caps.get(1).is_some() || !raw_line.starts_with(' ');
            let name = caps[2].to_string();
            let sym_id = make_symbol_id(rel_path, "enum", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "enum".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub,
            });
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_notation.captures(raw_line) {
            let is_pub = caps.get(1).is_some() || !raw_line.starts_with(' ');
            let name = caps[2].trim_matches('"').to_string();
            let sym_id = make_symbol_id(rel_path, "notation", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "notation".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub,
            });
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_subscript.captures(raw_line) {
            let is_pub = caps.get(1).is_some() || !raw_line.starts_with(' ');
            let name = caps[2].to_string();
            let sym_id = make_symbol_id(rel_path, "subscript", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "subscript".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub,
            });
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_impl.captures(raw_line) {
            let name = caps[1].to_string();
            let sym_id = make_symbol_id(rel_path, "impl", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "impl".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub: false,
            });
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_const.captures(raw_line) {
            let is_pub = caps.get(1).is_some() || true;
            let name = caps[2].to_string();
            let sym_id = make_symbol_id(rel_path, "const", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "const".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub,
            });
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_let.captures(raw_line) {
            let is_pub = caps.get(1).is_some();
            let name = caps[2].to_string();
            let sym_id = make_symbol_id(rel_path, "let", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "let".to_string(),
                line: line_no,
                signature: trimmed.chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub,
            });
            pending_doc.clear();
            continue;
        }

        if let Some(caps) = r.item_check.captures(raw_line) {
            check_idx += 1;
            let expr = caps[1].trim();
            let name = format!("check#{check_idx}");
            let sym_id = make_symbol_id(rel_path, "check", &name, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name,
                kind: "check".to_string(),
                line: line_no,
                signature: format!("check {expr}").chars().take(180).collect(),
                doc: trim_doc(&pending_doc),
                lang: lang.to_string(),
                is_pub: false,
            });
            pending_doc.clear();
            continue;
        }

        pending_doc.clear();
    }

    out.summary = trim_doc(&summary_lines);
    out
}

fn resolve_mimas_or_lit_target(
    dir: &str,
    raw: &str,
    all_files: &HashSet<String>,
    stem_index: &HashMap<String, Vec<String>>,
) -> (String, String) {
    let clean = raw.trim().trim_start_matches("./");
    // 1. Sibling resolution (`foo.lina`, `foo.memex`, `foo-kit.lina`).
    let candidates = [
        join_rel(dir, clean),
        join_rel(dir, &format!("{clean}.lina")),
        join_rel(dir, &format!("{clean}.memex")),
        join_rel(dir, &format!("{clean}-kit.lina")),
        format!("host/web/lessons/{clean}.memex"),
        format!("host/web/lessons/{clean}.lina"),
        format!("host/web/lessons/{clean}-kit.lina"),
        format!("host/web/memex/{clean}.lina"),
    ];
    for c in candidates {
        if all_files.contains(&c) {
            return ("file".to_string(), c);
        }
    }
    // 2. Stem lookup across repo (preferring `.lina` / `.memex`).
    let key = clean.rsplit('/').next().unwrap_or(clean);
    if let Some(matches) = stem_index.get(key) {
        if let Some(best) = matches
            .iter()
            .find(|p| p.ends_with(".lina") || p.ends_with(".memex") || p.ends_with(".mimas") || p.ends_with(".memex"))
        {
            return ("file".to_string(), best.clone());
        }
    }
    ("module".to_string(), clean.to_string())
}

fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}
