//! The `nina` seed page's `use layout` program. The same source
//! `seedNina` keeps in `NINA_LAYOUT` (host/web/src/App.svelte) and
//! evals through `replEval`. Pins the contract the page relies on:
//! `page(w)` returns a `std::parse::Value` array of `{id,x,y,w,h}`
//! objects that `to_json` writes out, one per named node.

use literate_eval::repl::Repl;

const NINA_LAYOUT: &str = r#"// this page's own geometry — a taffy flexbox, computed by mimas.
// page(w) is called with the real viewport width and re-run on
// resize. The composition breathes: wide gets story|facets side by
// side, narrow stacks them.
use layout;
use std::parse;

fn page(w: float) -> parse::Value {
    layout::reset();
    let narrow = w < 780.0;
    let mid = if narrow {
        layout::column(24.0, [
            layout::flex("story", 5.0),
            layout::leaf("demo", 0.0, 340.0),
            layout::flex("facets", 8.0),
        ])
    } else {
        let left = layout::column(24.0, [
            layout::flex("story", 1.0),
            layout::leaf("demo", 0.0, 340.0),
        ]);
        layout::row(24.0, [
            layout::grow(left, 2.0),
            layout::flex("facets", 3.0),
        ])
    };
    let tree = layout::column(28.0, [
        layout::leaf("title", 0.0, 96.0),
        layout::leaf("tagline", 0.0, 58.0),
        layout::leaf("gem", 0.0, if narrow { 500.0 } else { 620.0 }),
        layout::grow(mid, 1.0),
        layout::leaf("layout", 0.0, 560.0),
        layout::leaf("foot", 0.0, 46.0),
    ]);
    let h = if narrow { 3000.0 } else { 2400.0 };
    let rects = layout::compute(tree, 0.0, 0.0, w, h);
    // layout rects and the sheet's card rects both anchor top-left, y down
    parse::Value::Array(rects.map(|r| parse::Value::Object({
        id : parse::Value::String(r.id),
        x : parse::Value::Number(r.x), y : parse::Value::Number(r.y),
        w : parse::Value::Number(r.w), h : parse::Value::Number(r.h)})))
}
"#;

/// Every named node the page driver reads a rect for.
const NAMED: [&str; 8] = [
    "title", "tagline", "gem", "story", "demo", "facets", "layout", "foot",
];

#[test]
fn nina_page_program_computes_named_rects() {
    let mut repl = Repl::new();
    let out = repl.eval(NINA_LAYOUT);
    assert_eq!(out.err, None);
    assert!(out.committed);

    for (w, lit) in [(1000.0, "1000.0"), (600.0, "600.0")] {
        let out = repl.eval(&format!("std::parse::to_json(page({lit}))"));
        assert_eq!(out.err, None, "page({w}) failed");
        let json: serde_json::Value =
            serde_json::from_str(out.out.trim()).expect("echoed value is JSON");
        let rects = json.as_array().expect("page(w) is an array");
        let ids: Vec<&str> = rects
            .iter()
            .filter_map(|r| r["id"].as_str())
            .filter(|id| !id.is_empty())
            .collect();
        for name in NAMED {
            assert!(ids.contains(&name), "no rect for `{name}` in {ids:?}");
        }
        // story/facets split: side by side when wide, stacked narrow.
        let at = |id: &str| {
            rects
                .iter()
                .find(|r| r["id"].as_str() == Some(id))
                .unwrap()
                .clone()
        };
        let (story, facets) = (at("story"), at("facets"));
        if w >= 780.0 {
            assert_eq!(story["y"], facets["y"]);
            assert!(facets["x"].as_f64().unwrap() > story["x"].as_f64().unwrap());
        } else {
            assert_eq!(story["x"], facets["x"]);
            assert!(facets["y"].as_f64().unwrap() > story["y"].as_f64().unwrap());
        }
    }
}
