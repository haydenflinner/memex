//! Tracey / Typst formal specification extractor (`spec/chapters/*.{typ,lit}`).
//!
//! Extracts `#r("id", title: "...", level: "...", refines: ..., parts: ...)` rules,
//! `#chapter("name", tier)`, `#gl(...)` vocabulary entries, and `spec_refines`/`spec_parts` edges.

use crate::extract::make_symbol_id;
use crate::types::{EdgeRecord, FileExtraction, SpecRuleRecord, SymbolRecord};
use regex::Regex;
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

struct SpecRegexes {
    chapter: Regex,
    rule_start: Regex,
    title: Regex,
    level: Regex,
    refines: Regex,
    parts: Regex,
    quoted: Regex,
    glossary: Regex,
    heading: Regex,
}

fn rx() -> &'static SpecRegexes {
    static RX: OnceLock<SpecRegexes> = OnceLock::new();
    RX.get_or_init(|| SpecRegexes {
        chapter: Regex::new(r#"#chapter\(\s*"([^"]+)""#).unwrap(),
        rule_start: Regex::new(r#"#r\(\s*"([^"]+)""#).unwrap(),
        title: Regex::new(r#"title\s*:\s*"([^"]+)""#).unwrap(),
        level: Regex::new(r#"level\s*:\s*"([^"]+)""#).unwrap(),
        refines: Regex::new(r"refines\s*:\s*(\([^)]*\)|\x22[^\x22]+\x22)").unwrap(),
        parts: Regex::new(r"parts\s*:\s*(\([^)]*\)|\x22[^\x22]+\x22)").unwrap(),
        quoted: Regex::new(r#""([^"]+)""#).unwrap(),
        glossary: Regex::new(r#"#gl\(\s*"([^"]+)""#).unwrap(),
        heading: Regex::new(r"^=+\s+(.+?)\s*$").unwrap(),
    })
}

pub fn extract_spec_rules_from_text(rel_path: &str, content: &str) -> FileExtraction {
    let r = rx();
    let mut out = FileExtraction::default();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_rules: HashSet<String> = HashSet::new();

    let default_chapter = Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("spec")
        .to_string();
    let mut chapter = r
        .chapter
        .captures(content)
        .map(|c| c[1].to_string())
        .unwrap_or(default_chapter);

    let lines: Vec<&str> = content.lines().collect();
    for (idx, raw_line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();

        if let Some(caps) = r.chapter.captures(raw_line) {
            chapter = caps[1].to_string();
        }

        if let Some(caps) = r.heading.captures(trimmed) {
            out.headings.push(caps[1].trim().to_string());
        }

        if let Some(caps) = r.glossary.captures(raw_line) {
            let term = caps[1].to_string();
            let sym_id = make_symbol_id(rel_path, "glossary", &term, line_no, &mut seen_ids);
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name: term,
                kind: "glossary".to_string(),
                line: line_no,
                signature: trimmed.chars().take(160).collect(),
                doc: String::new(),
                lang: "typst".to_string(),
                is_pub: true,
            });
        }

        if let Some(caps) = r.rule_start.captures(raw_line) {
            let rule_id = caps[1].to_string();
            if !seen_rules.insert(rule_id.clone()) {
                continue;
            }
            // Capture the full `#r(...)` header across up to 8 lines until `)[` or `)`.
            let mut header = String::new();
            for j in idx..(idx + 8).min(lines.len()) {
                header.push_str(lines[j]);
                header.push(' ');
                if lines[j].contains(")[") || lines[j].trim_end().ends_with(')') {
                    break;
                }
            }
            let title = r
                .title
                .captures(&header)
                .map(|c| c[1].to_string())
                .unwrap_or_else(|| rule_id.clone());
            let level = r
                .level
                .captures(&header)
                .map(|c| c[1].to_string())
                .unwrap_or_else(|| "must".to_string());

            out.spec_rules.push(SpecRuleRecord {
                rule_id: rule_id.clone(),
                file_path: rel_path.to_string(),
                line: line_no,
                title: title.clone(),
                level: level.clone(),
                chapter: chapter.clone(),
            });

            let sym_id = format!("spec:{rule_id}");
            seen_ids.insert(sym_id.clone());
            out.symbols.push(SymbolRecord {
                id: sym_id,
                file_path: rel_path.to_string(),
                name: rule_id.clone(),
                kind: "spec_rule".to_string(),
                line: line_no,
                signature: format!("#r(\"{rule_id}\", title: \"{title}\", level: \"{level}\")"),
                doc: title,
                lang: "typst".to_string(),
                is_pub: true,
            });

            if let Some(rc) = r.refines.captures(&header) {
                for q in r.quoted.captures_iter(&rc[1]) {
                    out.edges.push(EdgeRecord {
                        src_type: "spec_rule".to_string(),
                        src_id: rule_id.clone(),
                        dst_type: "spec_rule".to_string(),
                        dst_id: q[1].to_string(),
                        edge_kind: "spec_refines".to_string(),
                        file_path: rel_path.to_string(),
                        line: line_no,
                    });
                }
            }
            if let Some(pc) = r.parts.captures(&header) {
                for q in r.quoted.captures_iter(&pc[1]) {
                    out.edges.push(EdgeRecord {
                        src_type: "spec_rule".to_string(),
                        src_id: rule_id.clone(),
                        dst_type: "spec_rule".to_string(),
                        dst_id: q[1].to_string(),
                        edge_kind: "spec_parts".to_string(),
                        file_path: rel_path.to_string(),
                        line: line_no,
                    });
                }
            }
        }
    }

    if let Some(first_h) = out.headings.first() {
        out.summary = format!("Spec chapter {chapter}: {first_h}");
    }
    out
}
