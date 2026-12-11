//! `web/lessons/mimas.mimas`. The language deck. Its last slide draws
//! real link chips (`game::link`) instead of painted `[[brackets]]`;
//! this drives the deck headless to the last beat and clicks each chip
//! to check the emitted targets are seeded pages.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::GameOut;
use std::collections::HashMap;

const DT: f64 = 1.0 / 60.0;

/// Page-name → source over the seeded dirs, `use "page";` spliced in,
/// the same resolution the host applies. Book index pages (dsa, dcic,
/// mel…) come from `curriculum.ts`, not .mimas files, they're valid
/// link targets, so the test tracks them separately.
fn deck() -> (Game, HashMap<String, std::path::PathBuf>) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let mut pages = HashMap::new();
    for dir_name in ["games", "lessons", "story", "mel"] {
        for entry in std::fs::read_dir(root.join(dir_name)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("lina") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                pages.insert(stem.to_lowercase(), path);
            }
        }
    }
    // TS-defined pages resolve as link targets too. Leaf names are
    // `name:` entries across web/src/*.ts; book index pages are the
    // `members:` lists and `id:`s in shelves.ts. All since the shelves
    // refactor dropped curriculum.ts.
    let placeholder = pages["mimas"].clone();
    for entry in std::fs::read_dir(root.join("src")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("ts") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        for key in ["name: '", "id: '"] {
            for m in src.match_indices(key) {
                let rest = &src[m.0 + key.len()..];
                if let Some(end) = rest.find('\'') {
                    // A name that matches a shipped .mimas keeps the file.
                    pages
                        .entry(rest[..end].to_string())
                        .or_insert_with(|| placeholder.clone());
                }
            }
        }
        for m in src.match_indices("members: [") {
            let rest = &src[m.0..];
            let end = rest.find(']').unwrap_or(rest.len());
            for name in rest[..end].split('\'').skip(1).step_by(2) {
                pages
                    .entry(name.to_string())
                    .or_insert_with(|| placeholder.clone());
            }
        }
    }
    let src = std::fs::read_to_string(pages["mimas"].clone()).unwrap();
    let src = literate_eval::splice_includes(&src, |inc| {
        pages
            .get(&inc.to_lowercase())
            .and_then(|p| std::fs::read_to_string(p).ok())
    })
    .unwrap();
    (Game::compile(&src).unwrap(), pages)
}

fn input() -> Input {
    Input {
        dt: DT,
        ..Default::default()
    }
}

#[test]
fn last_slide_chips_link_to_seeded_pages() {
    let (mut g, pages) = deck();
    // One arrowright per frame walks the beat index to the last slide's
    // hold, the exits draw while `sc.bi >= beats.len() - 2`.
    for _ in 0..40 {
        g.feed_and_frame(
            input(),
            vec![Ev::KeyDown {
                player: 0,
                key: Key::ArrowRight,
            }],
        )
        .unwrap();
        g.take_out();
    }
    // Chip rects: bx = 520 + stage_x·80, ey = 488 (CY + 1.1·U, y down);
    // click each center. stage_x positions track EXITS in mimas.mimas.
    for (stage_x, want) in [(-4.4, "man-square"), (-1.0, "dsa"), (1.9, "dcic")] {
        let bw = want.len() as f64 * 13.0 + 30.0;
        let x = 520.0 + stage_x * 80.0 + bw / 2.0;
        g.feed_and_frame(
            input(),
            vec![Ev::MouseDown {
                player: 0,
                x,
                y: 488.0,
                button: "left".into(),
            }],
        )
        .unwrap();
        let links: Vec<String> = g
            .take_out()
            .iter()
            .filter_map(|o| match o {
                GameOut::Link { page, .. } => Some(page.clone()),
                _ => None,
            })
            .collect();
        assert!(
            links.iter().any(|p| p == want),
            "click at ({x}, 488) should link to {want}, got {links:?}"
        );
        assert!(pages.contains_key(want), "{want} should be a seeded page");
    }
}
