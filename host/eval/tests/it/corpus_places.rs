use literate_eval::{run_source, splice_includes};
use std::path::Path;

fn source(extra: &str) -> String {
    splice(&format!(
        "use game;\nuse squish;\nuse \"game-kit\";\nuse \"pedal-kit\";\n{extra}"
    ))
}

fn splice(text: &str) -> String {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    splice_includes(text, |name| {
        ["evalworld", "games", "lessons"].iter().find_map(|dir| {
            std::fs::read_to_string(web.join(dir).join(format!("{name}.lina"))).ok()
        })
    })
    .unwrap()
}

#[test]
fn grid_places_keep_edit_distance_and_snapshot_history() {
    let report = run_source(&splice(
        r#"
use "dsa-dp";
fn distances() -> bool {
    let distances: [int] = [];
    for ci in 0 .. 2 {
        let history: [S] = [];
        for s in trace_steps(ci) { history.push(s); }
        let last = history[history.len() - 1];
        let r = last.dp.len() - 1;
        let c = last.dp[r].len() - 1;
        if history[0].dp[r][c] != -1 { return false; }
        distances.push(last.dp[r][c]);
    }
    distances == [3, 3]
}
check distances()
"#,
    ));
    assert!(
        report.ok() && report.top_level_error.is_none(),
        "{report:?}"
    );
}

#[test]
fn frontier_place_removal_keeps_bfs_dfs_and_shortest_path() {
    let report = run_source(&splice(
        r#"
use "dsa-graph";
fn visited(front: bool) -> [int] {
    let parents = [-1 for _ in 8];
    let order: [int] = [];
    for s in walk(front, parents) { order = s.order; }
    order
}
fn shortest() -> [int] {
    let path: [int] = [];
    for s in trace_steps(2) { path = s.path; }
    path
}
check visited(true) == [0, 1, 2, 3, 4, 5, 6, 7]
check visited(false) == [0, 2, 6, 5, 7, 4, 1, 3]
check shortest() == [0, 1, 4, 7]
"#,
    ));
    assert!(
        report.ok() && report.top_level_error.is_none(),
        "{report:?}"
    );
}

// r[verify lina.reflect.for-fields]
// r[verify lina.sub.remove]
#[test]
fn reflected_world_places_keep_tombstone_and_sweep_policy() {
    let report = run_source(&source(
        r#"
fn roundtrip() -> bool {
    let w = empty_world();
    w.machines.push(new_machine(w.ops, "neg", 300.0px, 300.0px)!);
    let place = &w.machine[0];
    place.flash = 17;
    let changed = w.machines[0].flash == 17;
    place.remove();
    let marked = w.machines.gone[0] && named(w, "machine:0") == null;
    sweep_dead(w);
    changed && marked && w.machines.items.is_empty()
}
check roundtrip()
"#,
    ));
    assert!(
        report.ok() && report.top_level_error.is_none(),
        "{report:?}"
    );
}

#[test]
fn suffix_queue_places_keep_aho_failure_links() {
    let report = run_source(&splice(
        r#"
use "dsa-aho";
fn suffixes() -> bool {
    let t = t_aho();
    let links: [int] = [];
    for s in trace_suffix_steps(t) { links = s.suf; }
    links == t.suf
}
check suffixes()
"#,
    ));
    assert!(
        report.ok() && report.top_level_error.is_none(),
        "{report:?}"
    );
}

#[test]
fn reflected_world_names_reject_negative_and_missing_indices() {
    let report = run_source(&source(
        r#"
fn invalid_names() -> bool {
    let w = empty_world();
    let ok = true;
    for_fields!(World, w, [Thing] => |field| {
        if named(w, field.key + ":-1") != null { ok = false; }
        if named(w, field.key + ":0") != null { ok = false; }
        if w.position[field.key + ":-1"] != null { ok = false; }
    });
    ok && named(w, "nub:-1") == null && w.position["nub:-1"] == null
}
check invalid_names()
"#,
    ));
    assert!(
        report.ok() && report.top_level_error.is_none(),
        "{report:?}"
    );
}
