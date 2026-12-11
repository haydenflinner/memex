//! The camera as an input device (`host::pose()` → `GameOut::WantPose`
//! → `input.host.pose`). These tests feed joints through the input
//! channel headless, the way `evalworld_mic` feeds pitch: no camera and
//! no model, the host's tracker is mocked by the `Input` itself.

use literate_eval::game::{Game, HostState, Input, Joint, Skeleton, input_from_json};
use literate_eval::{DrawPrim, GameOut};

const DT: f64 = 1.0 / 60.0;

/// A page that asks for the body and draws one ring at the left wrist
/// when the body is seen and the wrist is sure.
const SRC: &str = r##"
use game;

loop {
    let p = host::pose();
    if p.seen && p.left_wrist.score > 0.3 {
        let (x, y) = game::to_world(p.left_wrist.x, p.left_wrist.y);
        game::ellipse(x - 10.0px, y - 10.0px, 20.0px, 20.0px, "#ffffff", "", 0.0px);
    }
    game::yield_frame();
}
"##;

fn frame(g: &mut Game, pose: Skeleton) -> (Vec<DrawPrim>, usize) {
    let input = Input {
        dt: DT,
        host: HostState {
            pose,
            ..Default::default()
        },
        ..Default::default()
    };
    let prims = g.feed_and_frame(input, vec![]).unwrap();
    let wanted = g
        .take_out()
        .into_iter()
        .filter(|o| matches!(o, GameOut::WantPose))
        .count();
    (prims, wanted)
}

// r[verify game.pose.ask]
// r[verify game.pose.frame]
#[test]
fn a_page_asks_for_the_body_and_reads_its_joints() {
    let mut g = Game::compile(SRC).unwrap();
    // no camera yet: the page asks, and draws nothing
    let (prims, wanted) = frame(&mut g, Skeleton::default());
    assert!(wanted >= 1, "host::pose() must emit want_pose");
    assert!(prims.is_empty(), "no body, no ring: {prims:?}");

    // a body arrives: the ring lands at the wrist
    let pose = Skeleton {
        on: true,
        seen: true,
        age: 0.02,
        left_wrist: Joint {
            x: 300.0,
            y: 500.0,
            score: 0.9,
        },
        ..Default::default()
    };
    let (prims, _) = frame(&mut g, pose);
    assert_eq!(prims.len(), 1, "one ring at the wrist: {prims:?}");
    let s = format!("{:?}", prims[0]);
    assert!(s.contains("290") && s.contains("490"), "the ring sits on the wrist, y down: {s}");

    // the wrist is hidden: its score drops and the ring goes
    let pose = Skeleton {
        left_wrist: Joint {
            x: 300.0,
            y: 500.0,
            score: 0.1,
        },
        ..pose
    };
    let (prims, _) = frame(&mut g, pose);
    assert!(prims.is_empty(), "an unsure wrist draws nothing: {prims:?}");
}

// r[verify game.pose.frame]
#[test]
fn the_hosts_json_fills_every_named_joint() {
    let joints: Vec<_> = (0..17).map(|i| serde_json::json!([i as f64, 100.0 + i as f64, 0.5])).collect();
    let v = serde_json::json!({"host": {"pose": {"on": true, "seen": true, "age": 0.04, "joints": joints}}});
    let (input, _) = input_from_json(&v);
    let p = input.host.pose;
    assert!(p.on && p.seen);
    assert_eq!(p.age, 0.04);
    assert_eq!((p.nose.x, p.nose.y), (0.0, 100.0));
    assert_eq!((p.left_wrist.x, p.right_wrist.x), (9.0, 10.0));
    assert_eq!((p.right_ankle.x, p.right_ankle.y, p.right_ankle.score), (16.0, 116.0, 0.5));
    assert_eq!(Skeleton::ORDER[9], "left_wrist");

    // a host that sends no pose block reads as off, and the frame parses
    let (off, _) = input_from_json(&serde_json::json!({"host": {}}));
    assert!(!off.host.pose.on && !off.host.pose.seen);
}

/// A displacement that says which way it points lands the right way up,
/// and a value measured the other way is refused at the draw call. This
/// is what the authoring reference tells a page author to rely on: y
/// grows down, so `50.0px↑` moves a point up the screen.
// r[verify game.pose.field]
// r[verify game.coords.y-down]
#[test]
fn a_direction_literal_cannot_draw_upside_down() {
    let at = |expr: &str| -> Result<String, String> {
        let src = format!("use game;\n\nloop {{\n    game::rect(100.0px, {expr}, 10.0px, 10.0px, \"#ffffff\", \"\", 0.0px);\n    game::yield_frame();\n}}\n");
        let mut g = Game::compile(&src)?;
        let prims = g.feed_and_frame(Input { dt: DT, ..Default::default() }, vec![]).unwrap();
        Ok(format!("{:?}", prims[0]))
    };
    assert!(at("300.0px + 50.0px↑").unwrap().contains("y: 250.0"), "up subtracts");
    assert!(at("300.0px + 50.0px↓").unwrap().contains("y: 350.0"), "down adds");
    assert!(at("{ let top = 240.0px; top + 34.0px↓ }").unwrap().contains("y: 274.0"), "a named y takes a down step");
    // a stick reads down-positive (pushed up is −1), so it scales a `↓` length
    assert!(at("{ let s = -0.5; 300.0px + s * 50.0px↓ }").unwrap().contains("y: 275.0"), "a stick pushed up moves up");
    assert!(at("{ let s = 0.5; 300.0px + s * 50.0px↓ }").unwrap().contains("y: 325.0"), "a stick pushed down moves down");
    let e = at("50.0px↑").unwrap_err();
    assert!(e.contains("point opposite ways"), "a y measured up is refused as a position, not drawn: {e}");
}
