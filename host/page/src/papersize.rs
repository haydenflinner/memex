//! The `paper` marker's grammar, the Rust twin of `host/web/src/papersize.ts`.
//!
//! ```text
//! <size> [portrait | landscape] [flip | fliptop] ["label"]
//! ```
//!
//! size is a named format (a3 a4 a5 a6 a7 letter legal square 16:9 4:3
//! phone) or a custom `W×H mm` / `WxHmm` / `WxH cm` / `WxH in` /
//! `WxH px`. Tokens split on spaces or `-`, case does not matter, and
//! `×` reads as `x`. `cm` and `in` convert to millimetres at parse, and
//! an optional quoted label rides the marker without being a size word.
//! Unknown text is A4 portrait. The thin's `paper` op parses with this, so both
//! bodies agree on every marker; the tests mirror `papersize.test.ts`.
//! r[impl page.paper.grammar] r[impl page.paper.size] r[impl page.paper.legacy] r[impl page.paper.units]

pub const A4_W: u32 = 1654; // 210 mm
pub const A4_H: u32 = 2339; // 297 mm
pub const PHONE_W: u32 = 1080;
pub const PHONE_H: u32 = 2340;

const UX: f64 = A4_W as f64 / 210.0; // page units per mm, across
const UY: f64 = A4_H as f64 / 297.0; // and down

#[derive(Debug, Clone, PartialEq)]
pub struct Paper {
    /// Canonical size name: `a4`, `letter`, `16:9`, `phone`, or `custom`.
    pub size: String,
    /// The sheet as laid out, after orientation, in millimetres.
    pub w_mm: f64,
    pub h_mm: f64,
    pub landscape: bool,
    pub flip: bool,
    pub flip_top: bool,
    /// Exact page units, set for `px` customs and the phone sheet.
    pub px: Option<(u32, u32)>,
    /// The marker's quoted label, case kept: `85x55mm "business card"`.
    pub label: Option<String>,
}

/// Named sizes in their natural orientation, millimetres.
fn named(k: &str) -> Option<(f64, f64)> {
    Some(match k {
        "a3" => (297.0, 420.0),
        "a4" => (210.0, 297.0),
        "a5" => (148.0, 210.0),
        "a6" => (105.0, 148.0),
        "a7" => (74.0, 105.0),
        "letter" => (215.9, 279.4),
        "legal" => (215.9, 355.6),
        "square" => (210.0, 210.0),
        "16:9" => (297.0, 297.0 * 9.0 / 16.0),
        "4:3" => (297.0, 222.75),
        _ => return None,
    })
}

/// A leading `W x H [mm|px]`: the two numbers, the unit, and the rest.
fn custom(t: &str) -> Option<(f64, f64, Option<&str>, &str)> {
    fn num(s: &str) -> Option<(f64, &str)> {
        let int = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        if int == 0 {
            return None;
        }
        let mut end = int;
        if s[int..].starts_with('.') {
            let frac = s[int + 1..].find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len() - int - 1);
            if frac > 0 {
                end = int + 1 + frac;
            }
        }
        Some((s[..end].parse().ok()?, &s[end..]))
    }
    let (w, rest) = num(t)?;
    let rest = rest.trim_start().strip_prefix('x')?.trim_start();
    let (h, rest) = num(rest)?;
    let rest = rest.trim_start();
    for u in ["mm", "cm", "in", "px"] {
        if let Some(r) = rest.strip_prefix(u) {
            return Some((w, h, Some(u), r));
        }
    }
    Some((w, h, None, rest))
}

/// Millimetres per unit token; `px` is page units and converts nowhere.
fn unit_mm(u: &str) -> f64 {
    match u {
        "cm" => 10.0,
        "in" => 25.4,
        _ => 1.0,
    }
}

/// The quoted label, out of a marker's raw text, and the rest of the
/// marker. Only the first quoted span comes out; a second (or an
/// unclosed) quote stays in the text for `paper_problem` to flag.
fn split_label(raw: &str) -> (Option<String>, String) {
    let Some(a) = raw.find('"') else {
        return (None, raw.to_string());
    };
    let Some(b) = raw[a + 1..].find('"') else {
        return (None, raw.to_string());
    };
    let label = raw[a + 1..a + 1 + b].to_string();
    let rest = format!("{} {}", &raw[..a], &raw[a + 1 + b + 1..]);
    (Some(label), rest)
}

/// Parse a `paper` marker. Never fails: unknown text is A4 portrait.
pub fn parse_paper(text: &str) -> Paper {
    let (label, bare) = split_label(text.trim());
    let lower = bare.to_lowercase().replace('×', "x");
    let mut t = lower.as_str();
    let mut size = String::new();
    let (mut w, mut h) = (0.0, 0.0);
    let mut px = None;
    if let Some((cw, ch, unit, rest)) = custom(t) {
        size = "custom".into();
        (w, h) = (cw, ch);
        match unit {
            Some("px") => px = Some((cw.round() as u32, ch.round() as u32)),
            Some(u) => {
                // converted units store mm at 2 decimals — finer than
                // any real sheet, and it keeps 3.5x2in clean at 88.9
                w = (w * unit_mm(u) * 100.0).round() / 100.0;
                h = (h * unit_mm(u) * 100.0).round() / 100.0;
            }
            None => {}
        }
        t = rest;
    }
    let mut orient = None;
    let (mut flip, mut flip_top) = (false, false);
    for k in t.split(|c: char| c.is_whitespace() || c == '-').filter(|k| !k.is_empty()) {
        match k {
            "portrait" | "landscape" => orient = Some(k == "landscape"),
            "flip" => flip = true,
            "fliptop" => flip_top = true,
            "phone" if size.is_empty() => {
                size = "phone".into();
                px = Some((PHONE_W, PHONE_H));
                (w, h) = (PHONE_W as f64 / UX, PHONE_H as f64 / UY);
            }
            _ if size.is_empty() => {
                if let Some((nw, nh)) = named(k) {
                    size = k.into();
                    (w, h) = (nw, nh);
                }
            }
            _ => {}
        }
    }
    if size.is_empty() {
        size = "a4".into();
        (w, h) = (210.0, 297.0);
    }
    // Orientation only turns a sheet that is the other way round.
    let turn = matches!(orient, Some(true) if w < h) || matches!(orient, Some(false) if w > h);
    if turn {
        (w, h) = (h, w);
        px = px.map(|(a, b)| (b, a));
    }
    let label = label.filter(|l| !l.is_empty());
    Paper { size, w_mm: w, h_mm: h, landscape: w > h, flip, flip_top, px, label }
}

/// Why `text` is not a paper marker, or `None` when every word in it is
/// one the grammar knows. `parse_paper` never refuses, so a reader of
/// old pages still gets A4; a writer (the `paper` op) checks here first,
/// so a typo is refused instead of quietly becoming A4.
pub fn paper_problem(text: &str) -> Option<String> {
    let raw = text.trim();
    if raw.is_empty() {
        return Some("an empty paper marker".into());
    }
    let (label, bare) = split_label(raw);
    if label.as_deref().is_some_and(|l| l.trim().is_empty()) {
        return Some("an empty paper label".into());
    }
    if bare.contains('"') {
        return Some("a marker has one label".into());
    }
    let lower = bare.to_lowercase().replace('×', "x");
    if lower.trim().is_empty() {
        return Some(if label.is_none() { "an empty paper marker" } else { "a label needs a size" }.into());
    }
    let rest = custom(&lower).map(|(.., r)| r).unwrap_or(&lower);
    let mut sized = rest.len() != lower.len();
    for k in rest.split(|c: char| c.is_whitespace() || c == '-').filter(|k| !k.is_empty()) {
        let size = k == "phone" || named(k).is_some();
        let known = matches!(k, "portrait" | "landscape" | "flip" | "fliptop") || (size && !sized);
        sized |= size;
        if size && !known {
            return Some(format!("`{k}` is a second size; a marker has one size, then portrait|landscape, then flip|fliptop"));
        }
        if !known {
            return Some(format!(
                "`{k}` is not a paper word: sizes are a3 a4 a5 a6 a7 letter legal square 16:9 4:3 phone or WxHmm / WxHcm / WxHin / WxHpx, then portrait|landscape, then flip|fliptop, then an optional \"label\""
            ));
        }
    }
    None
}

/// The sheet in page units, `(width, height)`.
pub fn paper_units(p: &Paper) -> (u32, u32) {
    p.px.unwrap_or(((p.w_mm * UX).round() as u32, (p.h_mm * UY).round() as u32))
}

/// The canonical marker for a paper. It parses back to the same paper,
/// and A4 keeps the old words: `portrait`, `landscape`, `landscape-fliptop`.
pub fn paper_text(p: &Paper) -> String {
    let mut parts: Vec<String> = Vec::new();
    if p.size == "a4" {
        parts.push(if p.landscape { "landscape" } else { "portrait" }.into());
    } else if p.size == "custom" {
        let (u, a, b) = match p.px {
            Some((a, b)) => ("px", a as f64, b as f64),
            None => ("mm", p.w_mm, p.h_mm),
        };
        parts.push(format!("{}x{}{u}", trim(a), trim(b)));
    } else {
        parts.push(p.size.clone());
        let (nw, nh) = if p.size == "phone" {
            (PHONE_W as f64, PHONE_H as f64)
        } else {
            named(&p.size).unwrap_or((210.0, 297.0))
        };
        if (nw > nh) != p.landscape && nw != nh {
            parts.push(if p.landscape { "landscape" } else { "portrait" }.into());
        }
    }
    if p.flip_top {
        parts.push("fliptop".into());
    } else if p.flip {
        parts.push("flip".into());
    }
    let mut out = parts.join("-");
    if let Some(l) = &p.label {
        out.push_str(&format!(" \"{l}\""));
    }
    out
}

/// A number as the marker writes it: whole numbers bare, others to 2 places.
fn trim(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{}", (n * 100.0).round() / 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(t: &str) -> String {
        let (w, h) = paper_units(&parse_paper(t));
        format!("{w}x{h}")
    }
    fn mm(t: &str) -> String {
        let p = parse_paper(t);
        format!("{}x{}", p.w_mm, p.h_mm)
    }

    // r[verify page.paper.legacy]
    #[test]
    fn old_markers_keep_their_sheets() {
        assert_eq!(units("portrait"), format!("{A4_W}x{A4_H}"));
        assert_eq!(units("landscape"), format!("{A4_H}x{A4_W}"));
        assert_eq!(units("phone"), format!("{PHONE_W}x{PHONE_H}"));
        assert_eq!(units("a7"), "583x827");
        assert_eq!(units(""), format!("{A4_W}x{A4_H}"));
        assert_eq!(units("banana"), format!("{A4_W}x{A4_H}"));
        let f = parse_paper("portrait-flip");
        assert!(f.flip && !f.flip_top);
        let z = parse_paper("landscape-fliptop");
        assert!(z.flip_top && !z.flip);
        assert_eq!(units("landscape-fliptop"), format!("{A4_H}x{A4_W}"));
    }

    // r[verify page.paper.size]
    #[test]
    fn named_and_custom_sizes() {
        assert_eq!(mm("a3"), "297x420");
        assert_eq!(mm("a5 landscape"), "210x148");
        assert!(parse_paper("a5 landscape").landscape);
        assert_eq!(mm("letter"), "215.9x279.4");
        assert_eq!(mm("legal-landscape"), "355.6x215.9");
        assert_eq!(mm("square landscape"), "210x210");
        assert!(!parse_paper("square").landscape);
        assert!(parse_paper("16:9").landscape);
        assert_eq!(units("16:9"), "2339x1316");
        assert_eq!(units("16:9 portrait"), "1316x2339");
        assert_eq!(units("4:3"), "2339x1754");
        assert_eq!(mm("100x150mm"), "100x150");
        assert_eq!(parse_paper("100x150mm").size, "custom");
        // r[verify page.paper.units]
        assert_eq!(mm("8.5x5.5cm"), "85x55");
        assert_eq!(mm("3.5x2in"), "88.9x50.8");
        assert_eq!(paper_text(&parse_paper("3.5x2in")), "88.9x50.8mm");
        assert_eq!(units("8.5x5.5cm"), units("85x55mm"));
        assert_eq!(mm("2x3in landscape"), "76.2x50.8");
        assert!(parse_paper("2x3in landscape").landscape);
        assert_eq!(parse_paper("85x55mm \"business card (EU)\"").label.as_deref(), Some("business card (EU)"));
        assert_eq!(parse_paper("85x55mm \"Business Card\"").label.as_deref(), Some("Business Card"));
        assert_eq!(paper_text(&parse_paper("85x55mm \"business card (EU)\"")), "85x55mm \"business card (EU)\"");
        assert_eq!(paper_text(&parse_paper("2x3in-fliptop \"postcard\"")), "50.8x76.2mm-fliptop \"postcard\"");
        assert_eq!(mm("100 × 150 mm"), "100x150");
        assert_eq!(units("100x150mm"), format!("{}x{}", (100.0 * UX).round(), (150.0 * UY).round()));
        assert_eq!(units("1920x1080px"), "1920x1080");
        assert_eq!(mm("150x100mm portrait"), "100x150");
        assert!(parse_paper("100x150mm-fliptop").flip_top);
        assert_eq!(units("A5 LANDSCAPE"), units("a5 landscape"));
    }

    #[test]
    fn a_writer_can_tell_a_typo_from_a_marker() {
        for ok in ["portrait", "A5 Landscape", "100 × 150 mm", "1920x1080px-flip", "16:9-portrait", "letter-fliptop", "phone",
            "3.5x2in", "8.5x5.5cm", "85x55mm \"business card (EU)\""] {
            assert_eq!(paper_problem(ok), None, "{ok}");
        }
        for bad in ["", "banana", "a4 sideways", "a8", "100x150mm letter", "a5 a6",
            "85x55mm \"a\" \"b\"", "\"just a label\"", "85x55mm \"\""] {
            assert!(paper_problem(bad).is_some(), "{bad}");
        }
        assert!(paper_problem("85x55mm \"a\" \"b\"").unwrap().contains("one label"));
        assert!(paper_problem("\"just a label\"").unwrap().contains("needs a size"));
        assert!(paper_problem("letr").unwrap().contains("`letr`"));
        assert!(paper_problem("a5 a6").unwrap().contains("second size"));
    }

    // r[verify page.paper.grammar]
    #[test]
    fn the_canonical_marker_round_trips() {
        for t in [
            "portrait", "landscape", "landscape-fliptop", "portrait-flip", "phone", "a7", "a7-landscape", "letter",
            "legal-landscape", "square", "16:9", "16:9-portrait", "4:3", "100x150mm", "1920x1080px",
            "a5-landscape-fliptop",
        ] {
            let back = paper_text(&parse_paper(t));
            assert_eq!(back, t);
            assert_eq!(units(&back), units(t));
        }
        // loose spellings come back canonical
        assert_eq!(paper_text(&parse_paper("A5 Landscape")), "a5-landscape");
        assert_eq!(paper_text(&parse_paper("100 × 150 mm")), "100x150mm");
        assert_eq!(paper_text(&parse_paper("banana")), "portrait");
    }
}
