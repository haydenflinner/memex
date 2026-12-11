//! `web/games/geo-demo.mimas` end to end: the page's `io::fetch` ask
//! re-emits its fx until a reply lands on `input.host.ios`, then the
//! GeoJSON parses, the equirect fit runs, and the frame's prims are
//! the polygons. The pointer's inverse-projection ray-cast then lights
//! the feature under it. The reply here is a two-feature fixture
//! standing in for the PublicaMundi us-states body the page fetches
//! live (which the test sandbox can't reach).

use literate_eval::game::{Game, HostState, Input, IoReply};
use literate_eval::{DrawPrim, GameOut};

fn src() -> String {
    let src = crate::shipped("geo-demo").unwrap();
    literate_eval::splice_includes(&src, |inc| crate::shipped(inc)).unwrap()
}

/// A FeatureCollection: one `Polygon`, one two-part `MultiPolygon`,
/// `name`/`density` props like the real body.
const BODY: &str = concat!(
    r#"{"type":"FeatureCollection","features":["#,
    r#"{"type":"Feature","properties":{"name":"Testland","density":42.0},"#,
    r#""geometry":{"type":"Polygon","coordinates":[[[0,0],[10,0],[10,10],[0,10],[0,0]]]}},"#,
    r#"{"type":"Feature","properties":{"name":"Duoland","density":4.0},"#,
    r#""geometry":{"type":"MultiPolygon","coordinates":["#,
    r#"[[[20,0],[30,0],[30,5],[20,5],[20,0]]],"#,
    r#"[[[25,10],[28,10],[28,14],[25,14],[25,10]]]]}}"#,
    r#"]}"#
);

fn frame(g: &mut Game, input: Input) -> Vec<DrawPrim> {
    g.feed_and_frame(input, vec![]).unwrap()
}

#[test]
fn fetch_reply_parses_projects_and_draws() {
    let mut g = Game::compile(&src()).unwrap();

    // Frame 1: no reply yet — the ask emits its fx, the loading text
    // draws, nothing raises.
    let prims = frame(&mut g, Input::default());
    let outs = g.take_out();
    assert!(
        outs.iter().any(|o| matches!(o,
            GameOut::IoFetch { key, url }
                if key == "us-states" && url.contains("us-states.json"))),
        "expected the us-states ask, got {outs:?}"
    );
    assert!(
        prims.iter().any(|p| matches!(p,
            DrawPrim::Text { text, .. } if text.contains("loading"))),
        "expected the loading text"
    );

    // Frame 2: the reply lands — parse, fit and the static scene
    // build all run inside this frame's tick.
    let prims = frame(
        &mut g,
        Input {
            host: HostState {
                ios: vec![IoReply {
                    key: "us-states".into(),
                    kind: "fetch".into(),
                    ok: true,
                    status: 200,
                    body: BODY.into(),
                    error: "".into(),
                }],
                ..Default::default()
            },
            ..Default::default()
        },
    );
    // Testland + both Duoland parts: three filled rings, one each.
    let filled: Vec<_> = prims
        .iter()
        .filter(|p| matches!(p, DrawPrim::Path { closed: true, fill: Some(_), .. }))
        .collect();
    assert_eq!(filled.len(), 3, "expected the 3 rings drawn: {prims:?}");
    // The equirect fit lands inside the map rect (x 84..956, y 136..606:
    // MAP_Y is its top edge, and y counts down).
    for p in &filled {
        if let DrawPrim::Path { points, .. } = p {
            for &(x, y) in points {
                assert!((84.0..=956.0).contains(&x), "x {x} outside the map");
                assert!((136.0..=606.0).contains(&y), "y {y} outside the map");
            }
        }
    }

    // Frame 3: the pointer sits inside Testland (lon 5, lat 5). The
    // projected point is ~ (229, 430) — assert the hover ring and its
    // name label appear.
    let prims = frame(
        &mut g,
        Input {
            mouse_x: 229.0,
            mouse_y: 430.0,
            ..Default::default()
        },
    );
    assert!(
        prims.iter().any(|p| matches!(p,
            DrawPrim::Path { stroke: Some(([250, 204, 21, _], _)), .. })),
        "expected the gold hover ring"
    );
    assert!(
        prims.iter().any(|p| matches!(p,
            DrawPrim::Text { text, .. } if text.starts_with("Testland ·"))),
        "expected the hover readout: {:?}",
        prims.iter()
            .filter_map(|p| match p {
                DrawPrim::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    );
}
