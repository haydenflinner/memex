//! 📥/import/clean-text thin half: a fetched PDF as Nina page shapes.
//! The Rust twin of `host/web/src/app/importpdf.ts`: lopdf walks each
//! page's content stream into positioned text items (Tj/TJ/'/" under
//! a tracked Tf/Td/Tm/T*/Tc/Tw), `lines_of` regroups them on baselines
//! and reinserts gap-drawn spaces, the size histogram marks headings,
//! and the outline splits sections. Figures stay a named gap: thin
//! extracts no pixels.

use crate::importhtml::{ImportBlock, ImportDoc, ImportSection};
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::BTreeMap;

/// One shown-text item: baseline y, left x, right edge, text, font size.
#[derive(Clone)]
struct Item {
    x: f32,
    y: f32,
    end: f32,
    t: String,
    size: f32,
}

struct PdfLine {
    text: String,
    size: f32,
    page: u32,
}

// ── ToUnicode CMaps ─────────────────────────────────────────────

/// `<AB>` or `<ABCD>` hex into bytes; ignores whitespace. A non-hex
/// run ends the token.
fn hex_bytes(s: &str) -> Vec<u8> {
    let nibbles: Vec<u8> = s
        .bytes()
        .filter_map(|b| (b as char).to_digit(16).map(|d| d as u8))
        .collect();
    nibbles
        .chunks(2)
        .map(|c| (c[0] << 4) | c.get(1).copied().unwrap_or(0))
        .collect()
}

fn hex_u32(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim(), 16).ok()
}

/// A UTF-16BE hex string into text (`<0041>` → "A").
fn utf16_hex(s: &str) -> String {
    let units: Vec<u16> = hex_bytes(s)
        .chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| ((c[0] as u16) << 8) | c[1] as u16)
        .collect();
    String::from_utf16_lossy(&units)
}

/// The last UTF-16 unit of `s` plus `n` — bfrange's sequential form
/// counts on the final code point.
fn utf16_hex_plus(s: &str, n: u32) -> String {
    let mut units: Vec<u16> = hex_bytes(s)
        .chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| ((c[0] as u16) << 8) | c[1] as u16)
        .collect();
    if let Some(last) = units.last_mut() {
        *last = last.wrapping_add(n as u16);
    }
    String::from_utf16_lossy(&units)
}

#[derive(Default)]
struct CMap {
    map: BTreeMap<Vec<u8>, String>,
    /// Distinct code lengths, longest first — greedy match.
    lens: Vec<usize>,
}

/// A `begincodespacerange/beginbfchar/beginbfrange` CMap stream. The
/// parser is line-shaped on purpose: producers (pdfTeX included) put
/// one record per line, and a line that doesn't fit is skipped, not
/// fatal.
fn parse_cmap(bytes: &[u8]) -> CMap {
    let text = String::from_utf8_lossy(bytes);
    let mut m = CMap::default();
    let mut lens = Vec::new();
    let mut mode = "";
    for line in text.lines() {
        let line = line.split('%').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        // Real CMaps count-prefix the section verbs (`94 beginbfchar`).
        let verb = line.rsplit(' ').next().unwrap_or("");
        match verb {
            "begincodespacerange" => mode = "cs",
            "endcodespacerange" => mode = "",
            "beginbfchar" => mode = "bf",
            "endbfchar" => mode = "",
            "beginbfrange" => mode = "br",
            "endbfrange" => mode = "",
            v if v.starts_with("begin") || v.starts_with("end") => mode = "",
            _ => {}
        }
        if verb.starts_with("begin") || verb.starts_with("end") {
            continue;
        }
        let toks: Vec<&str> = line
            .split(|c| c == '<' || c == '>')
            .filter(|t| {
                !t.trim().is_empty() && t.trim_start().starts_with(|c: char| c.is_ascii_hexdigit())
            })
            .collect();
        match mode {
            "cs" => {
                if toks.len() >= 2 {
                    lens.push(toks[0].len() / 2);
                }
            }
            "bf" => {
                if toks.len() >= 2 {
                    m.map.insert(hex_bytes(toks[0]), utf16_hex(toks[1]));
                }
            }
            "br" => {
                if toks.len() >= 3 {
                    let lo = hex_bytes(toks[0]);
                    let (lo_i, hi_i) = match (hex_u32(toks[0]), hex_u32(toks[1])) {
                        (Some(a), Some(b)) => (a, b),
                        _ => continue,
                    };
                    let klen = lo.len();
                    if line.contains('[') {
                        // `<lo> <hi> [<d0> <d1> …]` — one dst per code.
                        for (n, d) in toks[2..].iter().enumerate() {
                            let v = lo_i + n as u32;
                            let code = (0..klen)
                                .map(|i| (v >> (8 * (klen - 1 - i))) as u8)
                                .collect::<Vec<u8>>();
                            if v <= hi_i {
                                m.map.insert(code, utf16_hex(d));
                            }
                        }
                    } else {
                        // `<lo> <hi> <dst>` — dst counts up with src.
                        for (n, v) in (lo_i..=hi_i).enumerate() {
                            let code = (0..klen)
                                .map(|i| (v >> (8 * (klen - 1 - i))) as u8)
                                .collect::<Vec<u8>>();
                            m.map.insert(code, utf16_hex_plus(toks[2], n as u32));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    lens.sort_unstable_by(|a, b| b.cmp(a));
    lens.dedup();
    m.lens = lens;
    m
}

// ── fonts ───────────────────────────────────────────────────────

#[derive(Default)]
struct FontInfo {
    cmap: Option<CMap>,
    /// Code → width in thousandths of em (from /Widths or /W).
    widths: BTreeMap<u32, f32>,
    default_w: f32,
}

impl FontInfo {
    /// Decode one text-showing string into (code, text) pairs: longest
    /// CMap code first, single bytes as the no-map fallback.
    fn decode(&self, b: &[u8]) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if let Some(c) = &self.cmap {
                let mut hit = None;
                for &l in &c.lens {
                    if i + l <= b.len() && c.map.contains_key(&b[i..i + l]) {
                        hit = Some(l);
                        break;
                    }
                }
                if let Some(l) = hit {
                    let key = &b[i..i + l];
                    let code = key.iter().fold(0u32, |a, &b| (a << 8) | b as u32);
                    out.push((code, c.map.get(key).cloned().unwrap_or_default()));
                    i += l;
                    continue;
                }
                // An unmapped code still spans its codespace length —
                // reading it byte by byte would split a `<0042>` into
                // NUL and 'B'. Emit the code point itself.
                if let Some(&l) = c.lens.iter().find(|&&l| i + l <= b.len()) {
                    let code = b[i..i + l].iter().fold(0u32, |a, &b| (a << 8) | b as u32);
                    out.push((
                        code,
                        char::from_u32(code)
                            .map(|ch| ch.to_string())
                            .unwrap_or_default(),
                    ));
                    i += l;
                    continue;
                }
            }
            out.push((b[i] as u32, (b[i] as char).to_string()));
            i += 1;
        }
        out
    }

    /// The glyph advance of `code` in em (1/1000 units in the font dict).
    fn width(&self, code: u32) -> f32 {
        self.widths.get(&code).copied().unwrap_or(self.default_w) / 1000.0
    }
}

fn obj_at<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Object> {
    match doc.dereference(o) {
        Ok((_, v)) => Some(v),
        Err(_) => None,
    }
}

fn dict_at<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    obj_at(doc, o)?.as_dict().ok()
}

fn num_at(o: &Object) -> f32 {
    o.as_float().unwrap_or(0.0)
}

/// `/W` array on a CIDFont: `c [w w w]` runs and `clo chi w` runs.
fn fill_w(widths: &mut BTreeMap<u32, f32>, arr: &[Object]) {
    let mut i = 0;
    while i < arr.len() {
        let c = arr[i].as_float().unwrap_or(-1.0) as i64;
        if c < 0 {
            i += 1;
            continue;
        }
        match arr.get(i + 1) {
            Some(Object::Array(ws)) => {
                for (n, w) in ws.iter().enumerate() {
                    widths.insert((c + n as i64) as u32, num_at(w));
                }
                i += 2;
            }
            Some(b) => {
                let c2 = b.as_float().unwrap_or(-1.0) as i64;
                let w = arr.get(i + 2).map(num_at).unwrap_or(0.0);
                if c2 >= c {
                    for code in c..=c2.min(c + 65535) {
                        widths.insert(code as u32, w);
                    }
                    i += 3;
                } else {
                    i += 1;
                }
            }
            None => break,
        }
    }
}

/// One font dictionary → what the walker needs: the ToUnicode map and
/// per-code widths. Simple fonts carry /Widths keyed off /FirstChar;
/// composite fonts carry /W + /DW on the descendant CIDFont.
fn font_info(doc: &Document, d: &Dictionary) -> FontInfo {
    let mut f = FontInfo {
        default_w: 500.0,
        ..FontInfo::default()
    };
    if let Ok(tu) = d.get(b"ToUnicode") {
        if let Some(Object::Stream(s)) = obj_at(doc, tu) {
            if let Ok(bytes) = s.get_plain_content_with_limit(1 << 20) {
                f.cmap = Some(parse_cmap(&bytes));
            }
        }
    }
    if let Ok(w) = d.get(b"FirstChar").and_then(|o| o.as_i64()) {
        if let Some(ws) = d
            .get(b"Widths")
            .ok()
            .and_then(|o| obj_at(doc, o))
            .and_then(|o| o.as_array().ok())
        {
            for (n, v) in ws.iter().enumerate() {
                f.widths.insert((w + n as i64) as u32, num_at(v));
            }
        }
    }
    if let Ok(descs) = d.get(b"DescendantFonts").and_then(|o| o.as_array()) {
        if let Some(desc) = descs.first().and_then(|o| dict_at(doc, o)) {
            if let Some(w) = desc
                .get(b"W")
                .ok()
                .and_then(|o| obj_at(doc, o))
                .and_then(|o| o.as_array().ok())
            {
                fill_w(&mut f.widths, w);
            }
            if let Ok(dw) = desc.get(b"DW").and_then(|o| o.as_float()) {
                f.default_w = dw;
            }
        }
    }
    if let Ok(fd) = d.get(b"FontDescriptor") {
        if let Some(desc) = dict_at(doc, fd) {
            if let Ok(mw) = desc.get(b"MissingWidth").and_then(|o| o.as_float()) {
                f.default_w = mw;
            }
        }
    }
    f
}

/// The page's `/Resources` → `/Font` name table, resolved. lopdf's
/// `get_page_fonts` answers both `/Resources <<…>>` and `/Resources n 0 R`
/// (a dict lands in `resource_dict`, a reference in `resource_ids` —
/// reading only the dict half silently yields zero fonts).
fn page_fonts(doc: &Document, page_id: ObjectId) -> BTreeMap<Vec<u8>, FontInfo> {
    doc.get_page_fonts(page_id)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, d)| (name, font_info(doc, d)))
        .collect()
}

// ── the content walk ────────────────────────────────────────────

#[derive(Default)]
struct Walk {
    items: Vec<Item>,
    cur: Option<Item>,
    x: f32,
    y: f32,
    lx: f32,
    ly: f32,
    tl: f32,
    size: f32,
    tc: f32,
    tw: f32,
    font: Vec<u8>,
}

impl Walk {
    fn newline(&mut self) {
        self.flush();
        self.x = self.lx;
        self.y = self.ly;
    }

    fn flush(&mut self) {
        if let Some(it) = self.cur.take() {
            if !it.t.trim().is_empty() {
                self.items.push(it);
            }
        }
    }

    /// A shown string into the open item (or a fresh one at the pen),
    /// advancing the pen by the font's own widths + spacing.
    fn show(&mut self, fonts: &BTreeMap<Vec<u8>, FontInfo>, raw: &[u8]) {
        let font = fonts.get(&self.font);
        let codes = font.map(|f| f.decode(raw)).unwrap_or_default();
        if codes.is_empty() && !raw.is_empty() {
            // No font context at all — byte-faithful fallback.
            codes_fallback(self, raw);
            return;
        }
        if self.cur.is_none() && !codes.is_empty() {
            self.cur = Some(Item {
                x: self.x,
                y: self.y,
                end: self.x,
                t: String::new(),
                size: self.size,
            });
        }
        for (code, text) in codes {
            if let Some(it) = &mut self.cur {
                it.t.push_str(&text);
            }
            let mut adv = font.map(|f| f.width(code)).unwrap_or(0.5) * self.size + self.tc;
            if code == 0x20 {
                adv += self.tw;
            }
            self.x += adv;
            if let Some(it) = &mut self.cur {
                it.end = it.end.max(self.x);
            }
        }
    }

    /// A TJ adjustment: a backward nudge is kerning; a forward move
    /// past the join threshold is a drawn space — split the item so
    /// `lines_of` reinserts it.
    fn adjust(&mut self, n: f32) {
        let shift = -n / 1000.0 * self.size;
        self.x += shift;
        if shift > (self.size * 0.12).max(0.5) {
            self.flush();
        } else if let Some(it) = &mut self.cur {
            it.end = it.end.max(self.x);
        }
    }
}

fn codes_fallback(w: &mut Walk, raw: &[u8]) {
    if w.cur.is_none() {
        w.cur = Some(Item {
            x: w.x,
            y: w.y,
            end: w.x,
            t: String::new(),
            size: w.size,
        });
    }
    for &b in raw {
        if let Some(it) = &mut w.cur {
            it.t.push(b as char);
        }
        w.x += w.size * 0.5;
        if let Some(it) = &mut w.cur {
            it.end = it.end.max(w.x);
        }
    }
}

fn str_operand(o: &Object) -> &[u8] {
    match o {
        Object::String(b, _) => b,
        _ => b"",
    }
}

/// One page's shown-text items, in stream order.
fn page_items(doc: &Document, page_id: ObjectId) -> Vec<Item> {
    let fonts = page_fonts(doc, page_id);
    let bytes = doc.get_page_content(page_id);
    let Ok(content) = Content::decode(&bytes) else {
        return Vec::new();
    };
    let mut w = Walk {
        tl: 12.0,
        size: 12.0,
        ..Walk::default()
    };
    for op in &content.operations {
        let ops = &op.operands;
        match op.operator.as_str() {
            "BT" => {
                w.flush();
                w.x = 0.0;
                w.y = 0.0;
                w.lx = 0.0;
                w.ly = 0.0;
            }
            "ET" => w.flush(),
            "Tf" => {
                if ops.len() >= 2 {
                    w.font = ops[0].as_name().unwrap_or_default().to_vec();
                    w.size = num_at(&ops[1]);
                }
            }
            "Td" | "TD" => {
                if ops.len() >= 2 {
                    let (tx, ty) = (num_at(&ops[0]), num_at(&ops[1]));
                    if op.operator == "TD" {
                        w.tl = -ty;
                    }
                    w.lx += tx;
                    w.ly += ty;
                    w.newline();
                }
            }
            "Tm" => {
                if ops.len() >= 6 {
                    w.flush();
                    w.lx = num_at(&ops[4]);
                    w.ly = num_at(&ops[5]);
                    w.x = w.lx;
                    w.y = w.ly;
                }
            }
            "T*" => {
                w.ly -= w.tl;
                w.newline();
            }
            "TL" => {
                if let Some(v) = ops.first() {
                    w.tl = num_at(v);
                }
            }
            "Tc" => {
                if let Some(v) = ops.first() {
                    w.tc = num_at(v);
                }
            }
            "Tw" => {
                if let Some(v) = ops.first() {
                    w.tw = num_at(v);
                }
            }
            "Tj" => {
                if let Some(o) = ops.first() {
                    w.show(&fonts, str_operand(o));
                }
            }
            "'" => {
                w.ly -= w.tl;
                w.newline();
                if let Some(o) = ops.first() {
                    w.show(&fonts, str_operand(o));
                }
            }
            "\"" => {
                if ops.len() >= 3 {
                    w.tw = num_at(&ops[0]);
                    w.tc = num_at(&ops[1]);
                    w.ly -= w.tl;
                    w.newline();
                    w.show(&fonts, str_operand(&ops[2]));
                }
            }
            "TJ" => {
                if let Some(Object::Array(arr)) = ops.first() {
                    for el in arr {
                        match el {
                            Object::String(b, _) => w.show(&fonts, b),
                            Object::Integer(n) => w.adjust(*n as f32),
                            Object::Real(n) => w.adjust(*n),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    w.flush();
    w.items
}

/// Items → lines: same baseline (within 2pt) is one line; its size is
/// the largest item's, its order left to right. 📥/import/clean-text:
/// a space the source drew as a gap comes back — an item starting past
/// the running right edge by more than a kerning's worth carries its
/// space as position. Twin of `linesOf` in importpdf.ts.
// r[impl app.import.spaces]
fn lines_of(items: Vec<Item>, page: u32) -> Vec<PdfLine> {
    let mut rows: Vec<(f32, Vec<&Item>)> = Vec::new();
    for it in &items {
        match rows.iter_mut().find(|(y, _)| (y - it.y).abs() < 2.0) {
            Some((_, v)) => v.push(it),
            None => rows.push((it.y, vec![it])),
        }
    }
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    rows.into_iter()
        .map(|(_, mut v)| {
            v.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
            let mut text = String::new();
            let mut size = 1.0f32;
            let mut end = f32::NEG_INFINITY;
            for it in v {
                if !text.is_empty() && it.x - end > (it.size * 0.12).max(0.5) {
                    text.push(' ');
                }
                text.push_str(&it.t);
                end = end.max(it.end);
                size = size.max(it.size);
            }
            PdfLine {
                text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                size,
                page,
            }
        })
        .collect()
}

/// The sizes a document sets text at: the mode is body text; a line at
/// least ~1.25x that reads as a heading, bigger still a bigger one.
fn heading_leveler(sizes: &[f32]) -> impl Fn(f32) -> usize {
    let mut hist: BTreeMap<u32, usize> = BTreeMap::new();
    for &s in sizes {
        *hist.entry(s.to_bits()).or_default() += 1;
    }
    let body = hist
        .iter()
        .max_by_key(|(_, n)| *n)
        .map(|(s, _)| f32::from_bits(*s))
        .unwrap_or(12.0);
    move |size| {
        if size >= body * 1.8 {
            1
        } else if size >= body * 1.25 {
            2
        } else {
            0
        }
    }
}

/// A /Info text string (Title, Rights, License, Copyright), "" when
/// absent.
fn info_str(doc: &Document, key: &[u8]) -> String {
    let info = doc.trailer.get(b"Info").ok().and_then(|o| dict_at(doc, o));
    info.and_then(|d| d.get(key).ok())
        .and_then(|o| lopdf::decode_text_string(o).ok())
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// The fetched bytes as an ImportDoc — text, headings and pages as the
/// browser path produces, figures a named gap.
// r[impl app.import.thin-pdf]
pub fn pdf_to_import(bytes: &[u8]) -> Result<ImportDoc, String> {
    let doc = Document::load_mem(bytes).map_err(|e| format!("pdf: {e}"))?;
    let title = {
        let t = info_str(&doc, b"Title");
        if t.is_empty() {
            "imported pdf".to_string()
        } else {
            t
        }
    };
    let license = {
        let l = info_str(&doc, b"Rights");
        if l.is_empty() {
            let l = info_str(&doc, b"License");
            if l.is_empty() {
                info_str(&doc, b"Copyright")
            } else {
                l
            }
        } else {
            l
        }
    };

    let mut all: Vec<PdfLine> = Vec::new();
    for (num, pid) in doc.get_pages() {
        all.extend(lines_of(page_items(&doc, pid), num));
    }
    let level = heading_leveler(&all.iter().map(|l| l.size).collect::<Vec<_>>());
    let marks: Vec<(String, usize)> = doc
        .get_toc()
        .map(|t| {
            t.toc
                .into_iter()
                .filter(|e| !e.title.is_empty() && e.page >= 1)
                .map(|e| (e.title, e.page))
                .collect()
        })
        .unwrap_or_default();

    // Sections: the outline when it names real titles, else one for
    // the whole document. Heading lines inside a section become `## `
    // md blocks — the TS twin's rule, line for line.
    let mut sections: Vec<ImportSection> = Vec::new();
    let mut cur = ImportSection {
        title: title.clone(),
        blocks: Vec::new(),
    };
    let mut seen: Option<&(String, usize)> = None;
    for l in &all {
        if let Some(m) = marks.iter().find(|(_, p)| *p == l.page as usize) {
            if Some(m) != seen {
                if !cur.blocks.is_empty() {
                    sections.push(std::mem::replace(
                        &mut cur,
                        ImportSection {
                            title: m.0.clone(),
                            blocks: Vec::new(),
                        },
                    ));
                } else {
                    cur.title = m.0.clone();
                }
                seen = Some(m);
            }
        }
        let h = level(l.size);
        let line = if h > 0 {
            format!("{} {}", "#".repeat(h + 1), l.text)
        } else {
            l.text.clone()
        };
        let join = match cur.blocks.last() {
            Some(b) => b.kind == "md" && h == 0 && !b.text.starts_with('#'),
            None => false,
        };
        if join {
            if let Some(b) = cur.blocks.last_mut() {
                b.text.push_str("\n\n");
                b.text.push_str(&line);
            }
        } else {
            cur.blocks.push(ImportBlock {
                kind: "md",
                text: line,
                src: None,
                alt: None,
            });
        }
    }
    if !cur.blocks.is_empty() {
        sections.push(cur);
    }
    if sections.is_empty() {
        sections.push(ImportSection {
            title: title.clone(),
            blocks: vec![ImportBlock {
                kind: "md",
                text: "(no extractable text)".to_string(),
                src: None,
                alt: None,
            }],
        });
    }
    Ok(ImportDoc {
        title,
        license,
        sections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Stream};

    /// A one-or-more-page PDF whose body font is Courier with a real
    /// /Widths table, content streams as given. The smallest honest
    /// fixture for the walk.
    fn test_pdf(streams: &[&str], title: &str) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let widths: Vec<Object> = (0..95).map(|_| Object::Integer(600)).collect();
        let font = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Courier",
            "FirstChar" => 32,
            "LastChar" => 126,
            "Widths" => widths,
        });
        let mut kids = Vec::new();
        for s in streams {
            let content_id = doc.add_object(Stream::new(dictionary! {}, s.as_bytes().to_vec()));
            let page_id = doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "MediaBox" => vec![0.into(), 0.into(), Object::Real(612.0), Object::Real(792.0)],
                "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                "Contents" => content_id,
            });
            kids.push(page_id.into());
        }
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => kids.clone(),
                "Count" => kids.len() as i64,
            }),
        );
        if !title.is_empty() {
            let info = doc.add_object(dictionary! {
                "Title" => Object::string_literal(title),
            });
            doc.trailer.set("Info", info);
        }
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn cmap_bfchar_and_bfrange() {
        let cmap = parse_cmap(
            b"1 begincodespacerange\n<00> <ff>\nendcodespacerange\n\
              1 beginbfchar\n<41> <03B6>\nendbfchar\n\
              2 beginbfrange\n<42> <44> <0391>\n<45> <46> [<0398> <0399>]\nendbfrange\n",
        );
        assert_eq!(cmap.map[&[0x41][..]], "ζ");
        assert_eq!(cmap.map[&[0x42][..]], "Α");
        assert_eq!(cmap.map[&[0x44][..]], "Γ");
        assert_eq!(cmap.map[&[0x45][..]], "Θ");
        assert_eq!(cmap.map[&[0x46][..]], "Ι");
    }

    #[test]
    fn cmap_two_byte_codes() {
        let cmap = parse_cmap(
            b"1 begincodespacerange\n<0000> <ffff>\nendcodespacerange\n\
              1 beginbfchar\n<0041> <0041>\nendbfchar\n",
        );
        let f = FontInfo {
            cmap: Some(cmap),
            ..FontInfo::default()
        };
        let dec = f.decode(&[0x00, 0x41, 0x00, 0x42]);
        assert_eq!(dec[0].1, "A");
        assert_eq!(dec[1].1, "B"); // unmapped code falls back to a byte
    }

    /// 📥/import/clean-text: an item past the running right edge by more
    /// than a kerning's worth carries its space as position; an abutting
    /// item joins without one.
    // r[verify app.import.spaces]
    #[test]
    fn lines_of_reinserts_gap_spaces() {
        let items = vec![
            Item {
                x: 100.0,
                y: 700.0,
                end: 121.6,
                t: "foo".into(),
                size: 12.0,
            },
            Item {
                x: 140.0,
                y: 700.0,
                end: 161.6,
                t: "bar".into(),
                size: 12.0,
            },
            Item {
                x: 161.0,
                y: 700.0,
                end: 182.6,
                t: "baz".into(),
                size: 12.0,
            },
        ];
        let lines = lines_of(items, 1);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "foo barbaz");
    }

    /// The same gap rule inside one TJ array: a forward adjustment past
    /// the threshold is a drawn space, a backward nudge is kerning.
    // r[verify app.import.spaces]
    #[test]
    fn tj_adjust_splits_words() {
        let pdf = test_pdf(
            &["BT /F1 12 Tf 100 700 Td [(writ) -250 (ing) 50 (done)] TJ ET"],
            "fixture",
        );
        let doc = pdf_to_import(&pdf).unwrap();
        let text = doc.sections[0]
            .blocks
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("writ ingdone"), "{text}");
        assert!(!text.contains("writingdone"), "{text}");
    }

    /// End to end on a two-page fixture: known block boundaries keep
    /// their spaces, a 24pt line over 12pt body reads as a heading, and
    /// /Info's Title names the doc.
    // r[verify app.import.thin-pdf]
    #[test]
    fn pdf_to_import_keeps_boundaries() {
        let pdf = test_pdf(
            &[
                "BT /F1 24 Tf 100 730 Td (Chapter head) Tj ET\n\
                 BT /F1 12 Tf 100 700 Td (number) Tj ET\n\
                 BT /F1 12 Tf 200 700 Td (field) Tj ET\n\
                 BT /F1 12 Tf 240 700 Td (F) Tj ET",
                "BT /F1 12 Tf 100 700 Td (page two) Tj ET",
            ],
            "A fixture",
        );
        let doc = pdf_to_import(&pdf).unwrap();
        assert_eq!(doc.title, "A fixture");
        let text = doc.sections[0]
            .blocks
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("## Chapter head"), "{text}");
        // The Masullo signature: every space here is drawn as position,
        // none as a glyph — `number field F`, never `numberfieldF`.
        assert!(text.contains("number field F"), "{text}");
        assert!(!text.contains("numberfield"), "{text}");
        assert!(text.contains("page two"), "{text}");
    }
}
