use literate_eval::game::{Game, HostState, Input, MarkerFrame, MarkerObservation, MarkerPoint, input_from_json};
use literate_eval::GameOut;

#[test]
fn raw_marker_frames_reach_nina_without_application_decoding() {
    let mut g = Game::compile(r##"
use game;
loop {
    let f = host::markers();
    if f.on && f.markers.len() > 0 {
        let m = f.markers[0];
        check m.id == 832;
        check m.corners[0].x == 0.25;
        check m.corners[0].y == 0.75;
        check f.time == 1.0s;
        game::text(20.0px, 20.0px, f"raw {m.id}", 12.0px, "#ffffff");
    }
    game::yield_frame();
}
"##).unwrap();
    let frame = MarkerFrame {
        on: true, seq: 7, time: 1.0, age: 0.05, width: 640, height: 360,
        markers: vec![MarkerObservation { id: 832, corners: vec![MarkerPoint { x: 0.25, y: 0.75 }; 4] }],
    };
    let primitives = g.feed_and_frame(Input { dt: 1.0 / 60.0, host: HostState { markers: frame, ..Default::default() }, ..Default::default() }, vec![]).unwrap();
    assert!(!primitives.is_empty());
    assert!(g.take_out().iter().any(|o| matches!(o, GameOut::WantMarkers)));
}

fn marker(id: i64, x: f64, y: f64, size: f64) -> MarkerObservation {
    MarkerObservation { id, corners: [(x, y), (x + size, y), (x + size, y + size), (x, y + size)]
        .into_iter().map(|(x, y)| MarkerPoint { x: x / 10.0, y: 1.0 - y / 10.0 }).collect() }
}

#[test]
fn nina_owns_deal_card_decoding_and_zone_reconstruction() {
    let kit = include_str!("../../../web/games/deal-perception-kit.lina").replace("use \"marker-kit\";", "");
    let src = format!("use game;\n{}\n{}\n{}", include_str!("../../../web/lessons/marker-kit.lina"), kit, r##"
loop {
    let layout = deal_read(host::markers());
    if layout.cards.len() == 1 && layout.conflicts.len() == 0 {
        let c = layout.cards[0];
        game::text(10.0px, 10.0px, f"{c.id}:{deal_zone_name(c.zone)}", 12.0px, "#ffffff");
    }
    game::yield_frame();
}
"##);
    let mut g = Game::compile(&src).unwrap();
    let mut markers = vec![marker(240, 0.57, 7.27, 0.3), marker(241, 3.68, 7.27, 0.3), marker(242, 3.68, 9.78, 0.3), marker(243, 0.57, 9.78, 0.3)];
    markers.push(marker(64, 3.165, 6.985, 0.3));
    markers.push(marker(320, 3.165, 10.065, 0.3));
    let frame = MarkerFrame { on: true, seq: 1, time: 1.0, markers, ..Default::default() };
    let prims = g.feed_and_frame(Input { dt: 1.0 / 60.0, host: HostState { markers: frame, ..Default::default() }, ..Default::default() }, vec![]).unwrap();
    assert!(format!("{prims:?}").contains("1:hand"), "{prims:?}");
}

#[test]
fn nina_owns_two_observation_flip_confirmation() {
    let kit = include_str!("../../../web/lessons/sightword-perception-kit.lina").replace("use \"marker-kit\";", "");
    let src = format!("use game;\n{}\n{}\n{}", include_str!("../../../web/lessons/marker-kit.lina"), kit, r##"
let table = sight_table();
loop {
    table = sight_read(table, host::markers(), 40);
    for flip in table.flips {
        game::text(10.0px, 10.0px, f"{flip.rank}:{flip.from}:{flip.to}", 12.0px, "#ffffff");
    }
    game::yield_frame();
}
"##);
    let mut g = Game::compile(&src).unwrap();
    for (i, (seq, face)) in [(1, 0), (2, 1), (3, 1), (3, 1)].into_iter().enumerate() {
        let frame = MarkerFrame { on: true, seq, time: seq as f64 * 0.1, markers: vec![marker(4 + face * 512, 3.20, 0.06, 0.3), marker(260 + face * 512, 3.20, 1.85, 0.3)], ..Default::default() };
        let prims = g.feed_and_frame(Input { dt: 1.0 / 60.0, host: HostState { markers: frame, ..Default::default() }, ..Default::default() }, vec![]).unwrap();
        if i == 2 { assert!(format!("{prims:?}").contains("4:0:1"), "{prims:?}"); }
        else { assert!(prims.is_empty(), "premature or repeated flip: {prims:?}"); }
    }
}

fn camera_source(path: &str) -> String {
    let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let source = std::fs::read_to_string(web.join(path)).unwrap();
    literate_eval::splice_includes(&source, |name| {
        ["games", "lessons"].into_iter().find_map(|dir| std::fs::read_to_string(web.join(dir).join(format!("{name}.lina"))).ok())
    }).unwrap()
}

#[test]
fn nina_sightword_page_looks_up_words_and_emits_its_existing_music() {
    use literate_eval::game::{Ev, Key};
    let csv = serde_json::to_string(include_str!("../../../web/lessons/typesetting/sightwords.csv")).unwrap();
    let src = format!("use std::polars::*;\nfn data(name: str) -> DataFrame! {{ if name == \"sightword-art\" {{ return std::polars::from_csv(\"word,seed,w,h,flora\\n\")! }} std::polars::from_csv({csv})! }}\n{}", camera_source("lessons/sightword-camera.lina"));
    let mut g = Game::compile(&src).unwrap();
    for (i, face) in [0, 1, 1].into_iter().enumerate() {
        let frame = MarkerFrame { on: true, seq: i as i64 + 1, time: i as f64 * 0.1, markers: vec![marker(4 + face * 512, 3.20, 0.06, 0.3), marker(260 + face * 512, 3.20, 1.85, 0.3)], ..Default::default() };
        let events = if i == 0 { vec![Ev::KeyDown { key: Key::S, player: 0 }] } else { vec![] };
        let prims = g.feed_and_frame(Input { dt: 1.0 / 60.0, host: HostState { markers: frame, ..Default::default() }, ..Default::default() }, events).unwrap();
        let out = g.take_out();
        let sounds = out.iter().filter(|o| matches!(o, GameOut::Sfx { .. })).count();
        assert_eq!(sounds, if i == 2 { 3 } else { 0 }, "Nina must own the spelling arpeggio: {out:?}");
        if i == 2 { assert!(format!("{prims:?}").contains("last big"), "{prims:?}"); }
    }
}

#[test]
fn nina_deal_camera_page_compiles_and_draws_its_own_status() {
    let mut g = Game::compile(&camera_source("games/deal-camera.lina")).unwrap();
    let prims = g.feed_and_frame(Input { dt: 1.0 / 60.0, ..Default::default() }, vec![]).unwrap();
    assert!(format!("{prims:?}").contains("No fresh observations"), "{prims:?}");
}

#[test]
fn input_json_preserves_frame_metadata_and_absence_is_off() {
    let (input, _) = input_from_json(&serde_json::json!({"host":{"markers": {
        "on":true,"seq":3,"time":4.5,"age":0.1,"width":640,"height":360,
        "markers":[{"id":1023,"corners":[{"x":0.2,"y":0.8}]}]
    }}}));
    assert_eq!(input.host.markers.seq, 3);
    assert_eq!(input.host.markers.time, 4.5);
    assert_eq!(input.host.markers.markers[0].id, 1023);
    let (empty, _) = input_from_json(&serde_json::json!({}));
    assert!(!empty.host.markers.on);
}
