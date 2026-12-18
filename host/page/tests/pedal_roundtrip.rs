//! Replay every prefix through the old and new root maps. The Lina rebake
//! command can collect the verified snapshots in a separate directory.
use data_encoding::BASE64;
use literate_page::Page;
use loro::{ContainerTrait, ExportMode, LoroDoc};
use std::{fs, path::PathBuf};

fn convert(tape: &str, count: usize) -> String {
    let original = LoroDoc::new();
    let converted = LoroDoc::new();
    let replay = LoroDoc::new();
    let cells = original.get_map("cells");
    let cards = replay.get_map("cards");
    let mut output = String::new();
    let mut chunks = 0;
    for line in tape.split_inclusive('\n') {
        let Some(update) = line.strip_prefix("u ") else {
            output.push_str(line);
            continue;
        };
        let (dt, data) = update.trim_end().split_once(' ').unwrap();
        let before = original.oplog_vv();
        let bytes = BASE64.decode(data.as_bytes()).unwrap();
        assert!(original.import(&bytes).unwrap().pending.is_none());
        let after = original.oplog_vv();
        // Both shipped tapes start with an empty snapshot. Keep it byte for byte.
        let bytes = if chunks == 0 {
            assert_eq!(before, after);
            bytes
        } else {
            let mut delta = original.export_json_updates(&before, &after).unwrap();
            for change in &mut delta.changes {
                for op in &mut change.ops {
                    if op.container == cells.id() {
                        op.container = cards.id();
                    }
                }
            }
            assert!(converted
                .import_json_updates(delta)
                .unwrap()
                .pending
                .is_none());
            assert_eq!(converted.oplog_vv(), after);
            converted.export(ExportMode::updates_owned(before)).unwrap()
        };
        assert!(replay.import(&bytes).unwrap().pending.is_none());
        assert!(replay.get_map("cells").is_empty());
        let current = original.get_map("cards");
        let source = if current.is_empty() { &cells } else { &current };
        assert_eq!(
            source.get_deep_value(),
            cards.get_deep_value(),
            "chunk {chunks}"
        );
        output.push_str(&format!("u {dt} {}", BASE64.encode(&bytes)));
        if line.ends_with('\n') {
            output.push('\n');
        }
        chunks += 1;
    }
    assert_eq!(chunks, count);
    assert!(!cards.is_empty());
    output
}

#[test]
#[ignore = "replays both full recordings for the offline rebake"]
fn shipped_pedal_roundtrip() {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web/src/assets");
    let pong_file = "making-of-pong.edittape";
    let asteroids_file = "making-of-asteroids.edittape";
    let pong = fs::read_to_string(assets.join(pong_file)).unwrap();
    let next = convert(&pong, 957);
    let asteroids = convert(
        &fs::read_to_string(assets.join(asteroids_file)).unwrap(),
        1578,
    );
    let mut welcome = Page::load(&fs::read(assets.join("welcome.loro")).unwrap()).unwrap();
    let mut matches = welcome.cards().into_iter().filter(|c| c.text == pong);
    let face = matches
        .next()
        .expect("Welcome must embed the shipped Pong tape");
    assert!(matches.next().is_none());
    welcome
        .splice_card(&face.id, 0, pong.encode_utf16().count(), &next)
        .unwrap();
    // Keep the superseded recording out of the published page history.
    let snapshot = welcome.export_state_only().unwrap();
    let check = Page::load(&snapshot).unwrap();
    assert!(check
        .cards()
        .iter()
        .any(|c| c.id == face.id && c.text == next));
    if let Some(path) = std::env::var_os("PEDAL_OUTPUT") {
        let out = PathBuf::from(path);
        fs::create_dir(&out).unwrap();
        fs::write(out.join(pong_file), next).unwrap();
        fs::write(out.join(asteroids_file), asteroids).unwrap();
        fs::write(out.join("welcome.loro"), snapshot).unwrap();
    }
}
