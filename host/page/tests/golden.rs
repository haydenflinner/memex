//! Golden (expect-test) coverage: a seeded page's user-visible
//! projections (cards and concatenated source) snapshotted so a
//! refactor that quietly reshapes the doc model fails loud.
//! `INSTA_UPDATE=always cargo test -p literate-page --test golden`
//! rewrites the snapshots under `tests/snapshots/`.

use insta::{assert_debug_snapshot, assert_snapshot};
use literate_page::Page;

#[test]
fn seeded_page_projection_is_stable() {
    let mut p = Page::with_name("golden").expect("page");
    // Distinct y for each test card, same-coords cards order by
    // random uuid tiebreak, which is stable per-doc but not
    // reproducible across runs.
    p.add_card(
        48.0,
        500.0,
        720.0,
        "code",
        "fn double(n: int) -> int {\n    n * 2\n}\n",
    )
    .unwrap();
    p.add_card(48.0, 600.0, 720.0, "prose", "= Title\n\nBody text.")
        .unwrap();
    // Ids mint fresh uuids, snapshot the visible shape, not the keys.
    let cards: Vec<(String, f64, f64, f64, String)> = p
        .cards()
        .into_iter()
        .map(|c| (c.kind, c.x, c.y, c.w, c.text))
        .collect();
    assert_debug_snapshot!(cards);
    assert_snapshot!(p.source().unwrap());
}
