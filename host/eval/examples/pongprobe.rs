// Scratch: does a late joiner see the held seats before its first step?
use literate_eval::sim::Sim;

fn splice(name: &str, seen: &mut std::collections::HashSet<String>) -> String {
    if !seen.insert(name.to_string()) {
        return String::new();
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    let src = std::fs::read_to_string(dir.join(format!("{name}.lina"))).unwrap();
    let mut out = String::new();
    for line in src.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("use \"") {
            if let Some(inc) = rest.strip_suffix("\";") {
                out.push_str(&splice(inc, seen));
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn dump(sim: &Sim, node: usize, label: &str) {
    let st = sim.node(node).chan_state("pong");
    let Some(loro::LoroValue::Map(m)) = &st else {
        println!("{label}: no state");
        return;
    };
    for (k, v) in m.iter() {
        if k.starts_with("seat:") || k.starts_with("who:") {
            println!("{label} {k} = {v:?}");
        }
    }
}

fn main() {
    let src = splice("pong-mp", &mut Default::default());
    let mut sim = Sim::new(&src, 2, 5).unwrap();
    for _ in 0..15 {
        sim.tick(&[]).unwrap();
    }
    let third = sim.join(&src).unwrap();
    println!("joiner chan_id = {:?}", sim.node(third).chan_id("pong"));
    dump(&sim, 0, "node0@15");
    dump(&sim, 1, "node1@15");
    // Feed node0's snapshot to the joiner directly — what the queued
    // hello frames will do — BEFORE the joiner's first step.
    if let Some(snap) = sim.node(0).chan_snapshot("pong") {
        sim.node_mut(third).chan_feed("pong", vec![snap]).unwrap();
    }
    dump(&sim, third, "joiner fed-not-stepped");
    for i in 0..3 {
        sim.tick(&[]).unwrap();
        dump(&sim, third, &format!("joiner t+{i}"));
    }
}
