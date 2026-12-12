//! Card flow on a thin (📐/card-flow, thin half). A positionless
//! `insert` lands under the real bottom of the lowest card, and
//! `relayout` restacks a page's cards in order, so flowed cards never
//! overlap. Heights come from the doc when the browser has written a
//! measured height back, and from [`est_card_height`] otherwise.

use literate_page::{Card, Page};

/// The flow's gap between cards, the browser's `CT_GAP`
/// (`host/web/src/app/containers.ts`).
pub const GAP: f64 = 14.0;
/// Where a flow starts on an empty page, the browser's default `x`/`y`.
pub const LEFT: f64 = 48.0;
pub const TOP: f64 = 48.0;
/// The browser never lets a card count as shorter than this.
const MIN_H: f64 = 48.0;

/// A card's height before anything has measured it: a port of
/// `estCardHeight` in `host/web/src/cardsize.ts`. Kinds whose estimate
/// there reads a parsed spec (`widget`, `level`, a `doc:` markdown ref,
/// a remote data card, sketch marks in code) take the plain-text
/// branch here; the browser's measured height replaces it on first
/// render.
// r[impl page.kind.table]
pub fn est_card_height(kind: &str, text: &str) -> f64 {
    let lines = text.split('\n').count() as f64;
    let t = kind_table();
    let kind = t.aliases.get(kind).map(String::as_str).unwrap_or(kind);
    // a first-line head can carry its own height (`// simtape`)
    for h in &t.heads {
        if h.kind == kind && text.trim_start().starts_with(h.head.as_str()) {
            if let Some(height) = &h.height {
                return height_of(height, text, lines);
            }
        }
    }
    match t.kinds.iter().chain(t.demoted.iter()).find(|k| k.id == kind).and_then(|k| k.height.as_ref()) {
        Some(height) => height_of(height, text, lines),
        None => prose_height(text),
    }
}

/// One row of `host/kinds.json`, the fields the thin reads.
#[derive(serde::Deserialize)]
struct KindRow {
    id: String,
    #[serde(default)]
    height: Option<serde_json::Value>,
}

#[derive(serde::Deserialize)]
struct HeadRow {
    head: String,
    kind: String,
    #[serde(default)]
    height: Option<serde_json::Value>,
}

#[derive(serde::Deserialize)]
struct KindTable {
    aliases: std::collections::HashMap<String, String>,
    heads: Vec<HeadRow>,
    kinds: Vec<KindRow>,
    /// Kinds demoted onto the browser's cardqi.lina registry: they keep
    /// their declared heights here (the twin stays synced) but no
    /// longer sit in the privileged `kinds` table.
    #[serde(default)]
    demoted: Vec<KindRow>,
}

/// The kind table both bodies read (`host/kinds.json`, H9).
fn kind_table() -> &'static KindTable {
    static T: std::sync::OnceLock<KindTable> = std::sync::OnceLock::new();
    T.get_or_init(|| serde_json::from_str(include_str!("../../kinds.json")).expect("kinds.json parses"))
}

/// A height spec of the table: `{h}` fixed, `{base, line}` per line, or
/// a named estimator. Sketch marks and parsed specs are the browser's;
/// its measured height replaces this estimate on first render.
fn height_of(spec: &serde_json::Value, text: &str, lines: f64) -> f64 {
    if let Some(h) = spec.get("h").and_then(|v| v.as_f64()) {
        return h;
    }
    if let (Some(b), Some(l)) = (spec.get("base").and_then(|v| v.as_f64()), spec.get("line").and_then(|v| v.as_f64())) {
        return b + lines * l;
    }
    match spec.as_str().unwrap_or("prose") {
        "mcq" => {
            let opts = text
                .split('\n')
                .filter(|l| {
                    let b = l.as_bytes();
                    b.len() >= 3 && b[0].is_ascii_lowercase() && b[1] == b')' && b[2].is_ascii_whitespace()
                })
                .count() as f64;
            96.0 + opts * 34.0
        }
        "widget" => 52.0,
        "data" => {
            let rows = (lines - 1.0).max(0.0);
            60.0 + rows.min(14.0) * 20.0 + if rows > 14.0 { 22.0 } else { 0.0 }
        }
        "markdown" => markdown_height(text),
        _ => prose_height(text),
    }
}

/// Markdown wraps like prose; `#` heads run taller, fenced lines are literal.
fn markdown_height(text: &str) -> f64 {
    let mut h = 20.0;
    let mut para = 0usize;
    let mut fence = false;
    let flush = |h: &mut f64, para: &mut usize| {
        if *para > 0 {
            *h += (*para as f64 / 110.0).ceil() * 21.0;
        }
        *para = 0;
    };
    for line in text.split('\n') {
        if line.starts_with("```") {
            flush(&mut h, &mut para);
            fence = !fence;
        } else if fence {
            h += 20.0;
        } else if is_md_head(line) {
            flush(&mut h, &mut para);
            h += 38.0;
        } else if line.trim().is_empty() {
            flush(&mut h, &mut para);
        } else {
            para += line.chars().count() + 1;
        }
    }
    flush(&mut h, &mut para);
    h
}

/// `^#{1,4}\s`
fn is_md_head(line: &str) -> bool {
    let n = line.bytes().take_while(|b| *b == b'#').count();
    (1..=4).contains(&n) && line[n..].chars().next().is_some_and(char::is_whitespace)
}

/// Prose: the typesetter soft-wraps single newlines into paragraphs.
fn prose_height(text: &str) -> f64 {
    let mut h = 20.0;
    let mut para = 0usize;
    for line in text.split('\n') {
        if line.starts_with('=') {
            if para > 0 {
                h += (para as f64 / 110.0).ceil() * 21.0;
            }
            para = 0;
            h += 36.0;
        } else if line.trim().is_empty() {
            if para > 0 {
                h += (para as f64 / 110.0).ceil() * 21.0;
            }
            para = 0;
        } else {
            para += line.chars().count() + 1;
        }
    }
    if para > 0 {
        h += (para as f64 / 110.0).ceil() * 21.0;
    }
    h
}

/// The height a card takes in the flow. The stored height is the
/// browser's measurement when one was written back; a thin-stamped
/// rect may hold a stale guess, so the larger of the two wins and a
/// card is never laid shorter than its text.
pub fn flow_height(c: &Card) -> f64 {
    c.h.max(est_card_height(&c.kind, &c.text)).max(MIN_H)
}

/// The `y` a positionless insert takes: under the lowest visible card,
/// or the flow's top on an empty page.
// r[impl page.insert.flow]
pub fn next_y(cards: &[Card]) -> f64 {
    cards
        .iter()
        .filter(|c| !c.hidden)
        .map(|c| c.y + flow_height(c) + GAP)
        .fold(None, |m: Option<f64>, b| Some(m.map_or(b, |m| m.max(b))))
        .unwrap_or(TOP)
}

/// The `y` an insert `after` card `a` takes: under its real bottom.
// r[impl page.insert.flow]
pub fn after_y(a: &Card) -> f64 {
    a.y + flow_height(a) + GAP
}

/// Restack every visible card into one column in reading order (by
/// `y`, ties by `x`), each under the last with the gap. Returns
/// `(id, x, y, w, h)` for every card whose rect changes. Cards keep
/// their `x` and width; their height becomes the flow height.
// r[impl page.insert.relayout]
pub fn relayout(cards: &[Card]) -> Vec<(String, f64, f64, f64, f64)> {
    let mut order: Vec<&Card> = cards.iter().filter(|c| !c.hidden).collect();
    order.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut y = TOP;
    let mut out = Vec::new();
    for c in order {
        let h = flow_height(c);
        if (c.y - y).abs() > 0.5 || (c.h - h).abs() > 0.5 {
            out.push((c.id.clone(), c.x, y, c.w, h));
        }
        y += h + GAP;
    }
    out
}

/// Pairs of visible cards whose rects overlap, as id pairs. Rects that
/// only touch do not count.
pub fn overlapping_pairs(cards: &[Card]) -> Vec<(String, String)> {
    let vis: Vec<&Card> = cards.iter().filter(|c| !c.hidden).collect();
    let mut out = Vec::new();
    for i in 0..vis.len() {
        for j in i + 1..vis.len() {
            let (a, b) = (vis[i], vis[j]);
            let x = a.x < b.x + b.w && b.x < a.x + a.w;
            let y = a.y < b.y + b.h && b.y < a.y + a.h;
            if x && y {
                out.push((a.id.clone(), b.id.clone()));
            }
        }
    }
    out
}

/// Apply [`relayout`] to a page in one pass. Returns how many cards moved.
pub fn relayout_page(page: &mut Page) -> Result<usize, String> {
    let moves = relayout(&page.cards());
    for (id, x, y, w, h) in &moves {
        page.set_card_rect(id, *x, *y, *w, *h).map_err(|e| e.to_string())?;
    }
    Ok(moves.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = 520.0;

    /// The 50 mixed cards: short and long markdown, code, prose with a
    /// heading, a data table, in a repeating mix.
    fn mixed(i: usize) -> (&'static str, String) {
        match i % 5 {
            0 => ("md", format!("## card {i}\n\nshort.")),
            1 => ("md", format!("## card {i}\n\n{}", "a long paragraph that wraps. ".repeat(20 + i))),
            2 => ("code", (0..(3 + i % 17)).map(|k| format!("let v{k} = {k}")).collect::<Vec<_>>().join("\n")),
            3 => ("prose", format!("= heading {i}\n\n{}", "prose text ".repeat(30))),
            _ => ("data", format!("t\nname\tn\n{}", (0..(i % 20)).map(|k| format!("r{k}\t{k}")).collect::<Vec<_>>().join("\n"))),
        }
    }

    /// The thin's insert, as `ops::insert` does it: positionless lands
    /// at `next_y`, with the estimated height stamped on the rect.
    fn insert(page: &mut Page, kind: &str, text: &str) -> String {
        let y = next_y(&page.cards());
        let id = page.add_card(LEFT, y, W, kind, text).unwrap();
        page.set_card_rect(&id, LEFT, y, W, est_card_height(kind, text)).unwrap();
        id
    }

    // r[verify page.insert.flow]
    #[test]
    fn fifty_mixed_inserts_never_overlap() {
        let mut page = Page::bare();
        for i in 0..50 {
            let (k, t) = mixed(i);
            insert(&mut page, k, &t);
        }
        let cards = page.cards();
        assert_eq!(cards.len(), 50);
        assert_eq!(overlapping_pairs(&cards), Vec::<(String, String)>::new());
        // the old rule (40 + 24·n, 170 tall) would overlap almost every pair
        let old: Vec<Card> = cards
            .iter()
            .enumerate()
            .map(|(n, c)| Card { y: 40.0 + 24.0 * n as f64, h: 170.0, ..c.clone() })
            .collect();
        assert!(overlapping_pairs(&old).len() > 40, "the 24-unit stack is the bug this replaces");
    }

    // r[verify page.insert.relayout]
    #[test]
    fn relayout_repairs_a_stacked_page_and_keeps_order() {
        let mut page = Page::bare();
        let mut ids = Vec::new();
        for i in 0..30 {
            let (k, t) = mixed(i);
            let id = page.add_card(60.0, 40.0 + 24.0 * i as f64, W, k, &t).unwrap();
            page.set_card_rect(&id, 60.0, 40.0 + 24.0 * i as f64, W, 170.0).unwrap();
            ids.push(id);
        }
        assert!(!overlapping_pairs(&page.cards()).is_empty());
        let moved = relayout_page(&mut page).unwrap();
        assert!(moved > 0);
        let cards = page.cards();
        assert_eq!(overlapping_pairs(&cards), Vec::<(String, String)>::new());
        let mut by_y: Vec<&Card> = cards.iter().collect();
        by_y.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert_eq!(by_y.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), ids, "reading order kept");
        // a second relayout is a no-op
        assert_eq!(relayout_page(&mut page).unwrap(), 0);
    }

    #[test]
    fn after_slots_under_the_real_bottom() {
        let mut page = Page::bare();
        let a = insert(&mut page, "md", &format!("## a\n\n{}", "words ".repeat(200)));
        let ca = page.cards().into_iter().find(|c| c.id == a).unwrap();
        let y = after_y(&ca);
        assert!(y >= ca.y + est_card_height("md", &ca.text) + GAP);
        assert!(est_card_height("md", &ca.text) > 170.0, "a long card is taller than the old stamp");
    }

    #[test]
    fn estimates_follow_the_browser() {
        assert_eq!(est_card_height("code", "a\nb\nc"), 44.0 + 3.0 * 26.0);
        assert_eq!(est_card_height("slide", ""), 720.0);
        assert_eq!(est_card_height("prose", "= T\n\nhi"), 20.0 + 36.0 + 21.0);
        assert_eq!(est_card_height("md", "## H\n\nhi"), 20.0 + 38.0 + 21.0);
        assert_eq!(est_card_height("data", "t\nh\n1\n2"), 60.0 + 3.0 * 20.0);
        assert_eq!(next_y(&[]), TOP);
    }
    // The table-driven estimate (host/kinds.json, H9) answers what the
    // hand-written match it replaced answered, for every kind in the
    // table and the heads that change a height.
    // r[verify page.kind.table]
    #[test]
    fn kind_table_heights_match_the_old_match() {
    fn old_height(kind: &str, text: &str) -> f64 {
        let lines = text.split('\n').count() as f64;
        match kind {
            "container" => 110.0,
            "slide" => 720.0,
            "world" | "derby" => 560.0,
            "fight" => 460.0,
            "gem" => 620.0,
            "sim" => 236.0,
            "video" => 260.0,
            "file" => 640.0,
            "model" | "cad" => 300.0,
            "web" => 80.0,
            "frame" | "game" => 560.0,
            "handwriting" => 190.0,
            "flip" => 250.0,
            "prose" if text.trim_start().starts_with("// simtape") => 330.0,
            "repl" | "shell" | "python" => 110.0 + lines * 44.0,
            "bot" => 44.0 + lines * 26.0,
            "chat" => 300.0,
            "prompt" => 220.0,
            "sponsor" => 110.0,
            "sale" => 120.0,
            "orders" => 160.0,
            "mcq" => {
                let opts = text
                    .split('\n')
                    .filter(|l| {
                        let b = l.as_bytes();
                        b.len() >= 3 && b[0].is_ascii_lowercase() && b[1] == b')' && b[2].is_ascii_whitespace()
                    })
                    .count() as f64;
                96.0 + opts * 34.0
            }
            "answer" => 180.0,
            "chart" => 44.0 + lines * 22.0,
            "code" | "cpp" | "goose" | "js" => 44.0 + lines * 26.0,
            "widget" => 52.0,
            "data" => {
                let rows = (lines - 1.0).max(0.0);
                60.0 + rows.min(14.0) * 20.0 + if rows > 14.0 { 22.0 } else { 0.0 }
            }
            "sheet" => 480.0,
            // the thin's default kind `md` renders as markdown
            "markdown" | "md" => markdown_height(text),
            _ => prose_height(text),
        }
    }

        let texts = ["", "a\nb\nc", "// simtape\nx", "## H\n\nhi", "a) one\nb) two\nq", "t\nh\n1\n2"];
        let t = kind_table();
        let mut kinds: Vec<String> = t.kinds.iter().chain(t.demoted.iter()).map(|k| k.id.clone()).collect();
        kinds.extend(["md".to_string(), "unknown-kind".to_string()]);
        // Kinds added to kinds.json after the old match was frozen, each
        // with the height its row gives and the commit that added it. The
        // same table is in web/test/kinds.test.ts.
        let added = |k: &str, t: &str| -> Option<f64> {
            Some(match k {
                "webkey" | "venture" => 330.0, // bf25cc40a
                "device" => 116.0,             // 354f3e5f1
                "geomap" => 420.0,             // a7b122bba
                "proof" => 44.0 + t.split('\n').count() as f64 * 22.0, // 86520d3c1
                "glasses" => 330.0,            // 2bbbbded8
                "voxel" => 640.0,              // 6ef2cf859
                "printproj" => 560.0,          // 8107a2e0b
                "livecards" => 716.0,          // ae7df5b70
                "vision" => 560.0,             // 9fba2208f
                "bento" => 44.0 + t.split('\n').count() as f64 * 26.0, // ed871fec8
                "text" => 44.0 + t.split('\n').count() as f64 * 26.0,
                "tty" => 430.0,                // 04964ab78
                "metrics" => 560.0,            // 1093788d7
                "notary" => 900.0,             // 26b3c9e97
                _ => return None,
            })
        };
        let mut diffs: Vec<String> = Vec::new();
        for k in &kinds {
            // `button`/`field` are new with the table; the old match gave them prose
            if k == "button" || k == "field" {
                continue;
            }
            for t in texts {
                let want = added(k, t).unwrap_or_else(|| old_height(k, t));
                let got = est_card_height(k, t);
                if got != want {
                    diffs.push(format!("{k} {t:?}: {got} vs {want}"));
                }
            }
        }
        assert!(diffs.is_empty(), "{}", diffs.join("\n"));
    }

}
