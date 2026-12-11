//! Printed tags as an input device (`host::tags()` → `GameOut::WantTags`
//! → `input.host.tags`). These tests feed tags through the input channel
//! headless, the way `pose` feeds joints: no camera and no detector, the
//! host's tracker is mocked by the `Input` itself.

use literate_eval::game::{Game, HostState, Input, Tag, TagPt, Tags, input_from_json};
use literate_eval::{DrawPrim, GameOut};

const DT: f64 = 1.0 / 60.0;

/// A page that asks for the tags and rings the top-left corner of tag 60.
const SRC: &str = r##"
use game;

loop {
    let cam = host::tags();
    for t in cam.found {
        if t.id == 60 {
            let (x, y) = game::to_world(t.tl.x, t.tl.y);
            game::ellipse(x - 10.0px, y - 10.0px, 20.0px, 20.0px, "#ffffff", "", 0.0px);
        }
    }
    game::yield_frame();
}
"##;

fn frame(g: &mut Game, tags: Tags) -> (Vec<DrawPrim>, usize) {
    let input = Input { dt: DT, host: HostState { tags, ..Default::default() }, ..Default::default() };
    let prims = g.feed_and_frame(input, vec![]).unwrap();
    let wanted = g.take_out().into_iter().filter(|o| matches!(o, GameOut::WantTags)).count();
    (prims, wanted)
}

fn square(id: i64, x: f64, y: f64, side: f64) -> Tag {
    Tag {
        id,
        hamming: 0,
        tl: TagPt { x, y },
        tr: TagPt { x: x + side, y },
        br: TagPt { x: x + side, y: y + side },
        bl: TagPt { x, y: y + side },
    }
}

// r[verify game.tags.ask]
// r[verify game.tags.frame]
#[test]
fn a_page_asks_for_the_tags_and_reads_their_corners() {
    let mut g = Game::compile(SRC).unwrap();
    // no camera yet: the page asks, and draws nothing
    let (prims, wanted) = frame(&mut g, Tags::default());
    assert!(wanted >= 1, "host::tags() must emit want_tags");
    assert!(prims.is_empty(), "no tag, no ring: {prims:?}");

    // two tags arrive: the ring lands on tag 60's top-left corner
    let tags = Tags { on: true, age: 0.03, seq: 7, found: vec![square(51, 40.0, 40.0, 80.0), square(60, 300.0, 500.0, 64.0)] };
    let (prims, _) = frame(&mut g, tags.clone());
    assert_eq!(prims.len(), 1, "one ring at the corner: {prims:?}");
    let s = format!("{:?}", prims[0]);
    assert!(s.contains("290") && s.contains("490"), "the ring sits on the corner, y down: {s}");

    // a finger covers tag 60: it leaves the list and the ring goes
    let tags = Tags { found: vec![square(51, 40.0, 40.0, 80.0)], seq: 8, ..tags };
    let (prims, _) = frame(&mut g, tags);
    assert!(prims.is_empty(), "a covered tag is not in the list: {prims:?}");
}

// r[verify game.tags.frame]
// r[verify game.mic.peak]
#[test]
fn the_host_json_carries_tags_and_the_mic_peak() {
    let v: serde_json::Value = serde_json::from_str(
        r#"{"dt": 0.016, "host": {
            "mic": {"hz": 0, "level": 0.02, "on": true, "peak": 0.41, "click": 0.3},
            "tags": {"on": true, "age": 0.05, "seq": 12, "found": [
                [60, 1, 10, 20, 110, 21, 111, 121, 9, 120],
                [61, 0, 1, 2]
            ]}
        }}"#,
    )
    .unwrap();
    let (input, _) = input_from_json(&v);
    assert_eq!(input.host.mic.peak, 0.41);
    assert_eq!(input.host.mic.click, 0.3);
    let t = &input.host.tags;
    assert!(t.on && t.seq == 12 && t.age == 0.05);
    assert_eq!(t.found.len(), 1, "a short row is dropped: {:?}", t.found);
    let tag = t.found[0];
    assert_eq!((tag.id, tag.hamming), (60, 1));
    assert_eq!((tag.tl.x, tag.tl.y, tag.br.x, tag.br.y), (10.0, 20.0, 111.0, 121.0));
    assert_eq!((tag.tr.x, tag.bl.y), (110.0, 120.0));

    // a session with no camera reads `on` false and an empty list
    let (off, _) = input_from_json(&serde_json::json!({"host": {}}));
    assert!(!off.host.tags.on && off.host.tags.found.is_empty());
}
