//! 📥/import thin half: a fetched HTML document as Nina page shapes.
//! The Rust twin of `host/web/src/app/importhtml.ts` — same walk, same
//! section rule, so an import reads the same whichever body ran it.
//!
//! One section per top heading level the document actually uses
//! (h1 if any, else h2, else the whole doc as one). A block is one
//! card's worth of markdown text; images name their source URL and
//! become figure cards when the importer can fetch them.

use html5ever::parse_document;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

pub struct ImportBlock {
    /// "md" prose text (pre rides inside it as a fence — imported code
    /// is foreign text, not Mimas), "img" with `src`/`alt`. "code" is
    /// spare the emitters honor if a converter ever sets it.
    pub kind: &'static str,
    pub text: String,
    pub src: Option<String>,
    pub alt: Option<String>,
}

pub struct ImportSection {
    pub title: String,
    pub blocks: Vec<ImportBlock>,
}

pub struct ImportDoc {
    pub title: String,
    /// License hints the page states: a meta name=license|dc.rights|
    /// copyright content, a rel=license href, or a Creative Commons
    /// link. "" means none stated — the importer keeps the page
    /// private then.
    pub license: String,
    pub sections: Vec<ImportSection>,
}

fn md(text: impl Into<String>) -> ImportBlock {
    ImportBlock {
        kind: "md",
        text: text.into(),
        src: None,
        alt: None,
    }
}

fn tag(h: &Handle) -> String {
    match &h.data {
        NodeData::Element { name, .. } => name.local.to_lowercase(),
        _ => String::new(),
    }
}

fn is_elem(h: &Handle) -> bool {
    matches!(h.data, NodeData::Element { .. })
}

/// `el.children` — element children only.
fn elem_children(h: &Handle) -> Vec<Handle> {
    h.children
        .borrow()
        .iter()
        .filter(|c| is_elem(c))
        .cloned()
        .collect()
}

fn attr(h: &Handle, name: &str) -> Option<String> {
    match &h.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| &*a.name.local == name)
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

/// The DOM's textContent: all descendant text, comments skipped.
fn text_content(h: &Handle) -> String {
    match &h.data {
        NodeData::Text { contents } => contents.borrow().to_string(),
        _ => h
            .children
            .borrow()
            .iter()
            .map(text_content)
            .collect::<Vec<_>>()
            .join(""),
    }
}

/// `textOf` — textContent squashed to single spaces.
fn text_of(h: &Handle) -> String {
    text_content(h)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `querySelector` first match, depth-first pre-order.
fn find_first(h: &Handle, f: &impl Fn(&Handle) -> bool) -> Option<Handle> {
    for c in h.children.borrow().iter() {
        if f(c) {
            return Some(c.clone());
        }
        if let Some(d) = find_first(c, f) {
            return Some(d);
        }
    }
    None
}

/// `querySelectorAll` in document order.
fn find_all(h: &Handle, f: &impl Fn(&Handle) -> bool, out: &mut Vec<Handle>) {
    for c in h.children.borrow().iter() {
        if f(c) {
            out.push(c.clone());
        }
        find_all(c, f, out);
    }
}

/// HTML's whitespace rule: a run of spaces and tabs is one space.
/// `inline` joins a link's re-emitted edge space with the text node's
/// own (`x <a> y</a>` → "x  [y]"), so the block that collects the
/// join squashes the run back to one.
// r[impl app.import.spaces]
fn squash_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending = false;
    for c in s.chars() {
        if c == ' ' || c == '\t' {
            pending = true;
        } else {
            if pending {
                out.push(' ');
                pending = false;
            }
            out.push(c);
        }
    }
    if pending {
        out.push(' ');
    }
    out
}

/// Inline markdown for an element: text nodes, links, emphasis and
/// code spans. Everything else flattens to its text.
fn inline(h: &Handle) -> String {
    match &h.data {
        NodeData::Text { contents } => contents.borrow().to_string(),
        NodeData::Element { .. } => {
            let kids = |h: &Handle| {
                h.children
                    .borrow()
                    .iter()
                    .map(inline)
                    .collect::<Vec<_>>()
                    .join("")
            };
            match tag(h).as_str() {
                "a" => {
                    // 📥/import/clean-text: a link's own edge spaces
                    // belong to the text around it — `<a>x </a>y` must
                    // not join as "xy".
                    let raw = kids(h);
                    let t = raw.trim();
                    let href = attr(h, "href").unwrap_or_default();
                    let inner = if href.is_empty() || href.starts_with('#') {
                        t.to_string()
                    } else if !t.is_empty() {
                        format!("[{t}]({href})")
                    } else {
                        format!("<{href}>")
                    };
                    if inner.is_empty() {
                        inner
                    } else {
                        let lead = if raw.chars().next().is_some_and(|c| c.is_whitespace()) {
                            " "
                        } else {
                            ""
                        };
                        let trail = if raw.chars().last().is_some_and(|c| c.is_whitespace()) {
                            " "
                        } else {
                            ""
                        };
                        format!("{lead}{inner}{trail}")
                    }
                }
                "strong" | "b" => format!("**{}**", kids(h)),
                "em" | "i" => format!("*{}*", kids(h)),
                "code" => format!("`{}`", text_content(h).replace('`', "'")),
                "br" => "\n".into(),
                // MathML keeps its readable form; TeX annotation wins.
                "math" => find_first(h, &|c| tag(c) == "annotation")
                    .map(|a| text_content(&a).trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| text_of(h)),
                _ => kids(h),
            }
        }
        _ => String::new(),
    }
}

/// h1–h6.
fn is_heading(h: &Handle) -> Option<u32> {
    let t = tag(h);
    let mut it = t.chars();
    if it.next() == Some('h') && t.len() == 2 {
        it.next()
            .and_then(|c| c.to_digit(10))
            .filter(|n| (1..=6).contains(n))
    } else {
        None
    }
}

/// One block element as markdown-ish lines, or None to skip it.
fn block_lines(h: &Handle, list_depth: usize) -> Option<String> {
    if is_heading(h).is_some() {
        return None; // handled by the section walk
    }
    match tag(h).as_str() {
        "p" => {
            let s = squash_spaces(inline(h).trim());
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        }
        "blockquote" => Some(
            squash_spaces(inline(h).trim())
                .split('\n')
                .map(|l| format!("> {}", l.trim_end()))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        "pre" => Some(format!(
            "```\n{}\n```",
            text_content(h).trim_end_matches('\n')
        )),
        "ul" | "ol" => {
            let ordered = tag(h) == "ol";
            let items: Vec<Handle> = elem_children(h)
                .into_iter()
                .filter(|c| tag(c) == "li")
                .collect();
            let pad = "  ".repeat(list_depth);
            Some(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, li)| {
                        let mark = if ordered {
                            format!("{}.", i + 1)
                        } else {
                            "-".into()
                        };
                        let own: String = squash_spaces(
                            &li.children
                                .borrow()
                                .iter()
                                .filter(|n| !(is_elem(n) && matches!(tag(n).as_str(), "ul" | "ol")))
                                .map(inline)
                                .collect::<Vec<_>>()
                                .join("")
                                .trim()
                                .to_string(),
                        );
                        let sub = elem_children(li)
                            .iter()
                            .filter(|c| matches!(tag(c).as_str(), "ul" | "ol"))
                            .filter_map(|s| block_lines(s, list_depth + 1))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if sub.is_empty() {
                            format!("{pad}{mark} {own}")
                        } else {
                            format!("{pad}{mark} {own}\n{sub}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        "figure" => None, // its <img> is picked up as an img block
        "table" => {
            let mut rows = Vec::new();
            find_all(h, &|c| tag(c) == "tr", &mut rows);
            if rows.is_empty() {
                return None;
            }
            let rows: Vec<Vec<String>> = rows
                .iter()
                .map(|tr| elem_children(tr).iter().map(text_of).collect())
                .collect();
            let head = &rows[0];
            let mut lines = vec![
                format!("| {} |", head.join(" | ")),
                format!(
                    "|{}|",
                    head.iter().map(|_| "---").collect::<Vec<_>>().join("|")
                ),
            ];
            for r in &rows[1..] {
                lines.push(format!("| {} |", r.join(" | ")));
            }
            Some(lines.join("\n"))
        }
        "hr" => Some("---".into()),
        // containers: the walk descends instead
        _ => None,
    }
}

/// License hints the document states: rel=license anchors, meta
/// dc.rights / license / copyright, or a Creative Commons href.
fn license_of(doc: &Handle) -> String {
    let meta = find_first(doc, &|h| {
        tag(h) == "meta"
            && attr(h, "name")
                .is_some_and(|n| matches!(n.as_str(), "dc.rights" | "license" | "copyright"))
    });
    if let Some(m) = meta {
        if let Some(c) = attr(&m, "content")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            return c;
        }
    }
    let rel = find_first(doc, &|h| {
        tag(h) == "a"
            && attr(h, "rel").is_some_and(|r| r.split_whitespace().any(|t| t == "license"))
    });
    if let Some(r) = rel {
        if let Some(h) = attr(&r, "href")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            return h;
        }
    }
    let mut anchors = Vec::new();
    find_all(
        doc,
        &|h| tag(h) == "a" && attr(h, "href").is_some(),
        &mut anchors,
    );
    anchors
        .iter()
        .find_map(|a| {
            let h = attr(a, "href").unwrap_or_default();
            (h.contains("creativecommons.org/licenses")
                || h.contains("creativecommons.org/publicdomain"))
            .then_some(h)
        })
        .unwrap_or_default()
}

/// The element the walk treats as the article body: <article>, or
/// <main>, or the body, else the document itself.
fn article_root(doc: &Handle) -> Handle {
    for t in ["article", "main", "body"] {
        if let Some(h) = find_first(doc, &|c| tag(c) == t) {
            return h;
        }
    }
    doc.clone()
}

struct Walk {
    level: u32,
    sections: Vec<ImportSection>,
    cur: ImportSection,
    pending: Vec<String>,
}

impl Walk {
    fn flush_text(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let t = self
            .pending
            .join("\n\n")
            .split("\n\n\n")
            .collect::<Vec<_>>()
            .join("\n\n")
            .trim()
            .to_string();
        if !t.is_empty() {
            self.cur.blocks.push(md(t));
        }
        self.pending.clear();
    }

    fn flush_section(&mut self) {
        self.flush_text();
        if !self.cur.blocks.is_empty() {
            let done = std::mem::replace(
                &mut self.cur,
                ImportSection {
                    title: String::new(),
                    blocks: vec![],
                },
            );
            self.sections.push(done);
        }
    }

    fn walk(&mut self, el: &Handle) {
        for kid in elem_children(el) {
            if let Some(h) = is_heading(&kid) {
                let text = text_of(&kid);
                if text.is_empty() {
                    continue;
                }
                if self.level > 0 && h <= self.level {
                    self.flush_section();
                    self.cur = ImportSection {
                        title: text,
                        blocks: vec![],
                    };
                } else {
                    self.flush_text();
                    let depth = (h - self.level.max(1) + 1).min(6) as usize;
                    self.cur
                        .blocks
                        .push(md(format!("{} {}", "#".repeat(depth), text)));
                }
                continue;
            }
            if tag(&kid) == "img" {
                self.flush_text();
                let src = attr(&kid, "src")
                    .or_else(|| attr(&kid, "data-src"))
                    .unwrap_or_default();
                if !src.is_empty() {
                    self.cur.blocks.push(ImportBlock {
                        kind: "img",
                        text: String::new(),
                        src: Some(src),
                        alt: Some(attr(&kid, "alt").unwrap_or_default()),
                    });
                }
                continue;
            }
            match block_lines(&kid, 0) {
                Some(lines) => self.pending.push(lines),
                None => self.walk(&kid),
            }
        }
    }
}

pub fn html_to_import(html: &str) -> ImportDoc {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    let doc = dom.document;
    let pick = |t: &str| -> Option<String> {
        find_first(&doc, &|h| tag(h) == t)
            .map(|h| text_of(&h))
            .filter(|s| !s.is_empty())
    };
    let title = find_first(&doc, &|h| {
        tag(h) == "meta" && attr(h, "property").as_deref() == Some("og:title")
    })
    .and_then(|m| attr(&m, "content"))
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
    .or_else(|| pick("title"))
    .or_else(|| pick("h1"))
    .unwrap_or_else(|| "imported page".into());
    let root = article_root(&doc);
    // The top heading level present under the article root.
    let split_at = ["h1", "h2", "h3"]
        .iter()
        .find(|t| find_first(&root, &|h| tag(h) == **t).is_some());
    let level = split_at
        .map(|t| t[1..].parse::<u32>().unwrap_or(0))
        .unwrap_or(0);

    let mut w = Walk {
        level,
        sections: Vec::new(),
        cur: ImportSection {
            title: title.clone(),
            blocks: vec![],
        },
        pending: vec![],
    };
    w.walk(&root);
    w.flush_section();
    let mut sections = w.sections;
    if sections.is_empty() {
        let plain = text_of(&root);
        if !plain.is_empty() {
            sections.push(ImportSection {
                title: title.clone(),
                blocks: vec![md(plain)],
            });
        }
    }
    ImportDoc {
        title,
        license: license_of(&doc),
        sections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_doc_sections() {
        let d = html_to_import(
            "<html><head><title>Spec One</title></head><body><article>\
             <h1>Alpha</h1><p>first <strong>bold</strong> <a href='/x'>link</a></p>\
             <h2>inner</h2><ul><li>one<li>two</ul>\
             <h1>Beta</h1><pre>line1\nline2</pre><img src='i.png' alt='pic'>\
             </article></body></html>",
        );
        assert_eq!(d.title, "Spec One");
        assert_eq!(d.sections.len(), 2);
        assert_eq!(d.sections[0].title, "Alpha");
        assert!(d.sections[0].blocks[0]
            .text
            .contains("first **bold** [link](/x)"));
        assert_eq!(d.sections[1].title, "Beta");
        assert!(d.sections[1]
            .blocks
            .iter()
            .any(|b| b.kind == "md" && b.text.contains("```\nline1\nline2\n```")));
        assert_eq!(
            d.sections[1]
                .blocks
                .iter()
                .find(|b| b.kind == "img")
                .unwrap()
                .src
                .as_deref(),
            Some("i.png")
        );
    }

    // 📥/import/clean-text: a link's own edge spaces belong to the text
    // around it — the trim that builds `[t](href)` must not join words.
    // r[verify app.import.spaces]
    #[test]
    fn link_edge_spaces_survive() {
        let d = html_to_import(
            "<html><body><article><p>see <a href='/x'>this page </a>now \
             and <a href='/y'> that</a> done</p></article></body></html>",
        );
        let text = &d.sections[0].blocks[0].text;
        assert!(text.contains("see [this page](/x) now"), "{text}");
        assert!(text.contains("and [that](/y) done"), "{text}");
    }

    #[test]
    fn license_meta_and_cc() {
        let d = html_to_import(
            "<html><head><meta name='copyright' content='CC0'></head><body><p>x</p></body></html>",
        );
        assert_eq!(d.license, "CC0");
        let d2 = html_to_import("<html><body><a href='https://creativecommons.org/licenses/by/4.0/'>cc</a></body></html>");
        assert_eq!(d2.license, "https://creativecommons.org/licenses/by/4.0/");
        let d3 = html_to_import("<html><body><p>none</p></body></html>");
        assert_eq!(d3.license, "");
    }
}
