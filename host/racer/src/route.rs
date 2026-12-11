//! The skeleton layer. Task-and-motion planning, dsa edition.
//!
//! A `Track`'s zone map decomposes it into components (maximal
//! connected runs of one zone id; shared zone-0 regions included).
//! Components and their adjacencies are the discrete layer: a
//! *skeleton* is a simple path through that graph from the component
//! holding the start to the component holding the finish. The
//! continuous layer (CEM/MPPI/beam) then solves each skeleton on a
//! masked track. The corridor structure is decided before a single
//! rollout, which is the whole point of TAMP: discrete search first,
//! physics second, never a mixed-mode elite set.
//!
//! Tiers of feasibility, cheapest first:
//!   0. geometric, `dist_to_finish` on the masked track must reach
//!      the start (kills disconnected and wrong-way skeletons before
//!      a single rollout),
//!   1. probe. A short-horizon planner run scores each surviving
//!      skeleton; successive halving keeps the leaders,
//!   2. solve. Full planner budget on the survivors.

use crate::track::{Track, WALL};
use std::collections::{HashMap, HashSet, VecDeque};

/// One component of the route graph: a connected run of cells that
/// all share a zone id.
#[derive(Clone, Debug)]
pub struct CompNode {
    pub zone: u8,
    /// Bounding box for debug/label output.
    pub bbox: (i32, i32, i32, i32),
    pub has_start: bool,
    pub has_finish: bool,
}

/// The discrete route structure of a track.
#[derive(Clone, Debug)]
pub struct RouteGraph {
    /// Component id per cell; `u16::MAX` where the cell is a wall.
    pub comp: Vec<u16>,
    pub nodes: Vec<CompNode>,
    /// Undirected adjacency (4-neighbour, a car can only transfer
    /// across a shared edge; diagonal contacts are corner-cut crashes).
    pub adj: Vec<Vec<usize>>,
    /// Crossing cells per edge (a,b) → list of (ax,ay,bx,by).
    pub contacts: HashMap<(usize, usize), Vec<(i32, i32, i32, i32)>>,
    pub w: i32,
    pub start: usize,
    pub finish: usize,
}

pub const NO_COMP: u16 = u16::MAX;

/// Flood-fill components of equal zone id over passable cells, then
/// edge-adjacency between components.
pub fn route_graph(t: &Track) -> RouteGraph {
    let n = (t.w * t.h) as usize;
    let mut comp = vec![NO_COMP; n];
    let mut nodes: Vec<CompNode> = vec![];
    for seed in 0..n {
        if comp[seed] != NO_COMP || t.cells()[seed] == WALL {
            continue;
        }
        let id = nodes.len() as u16;
        let (sx, sy) = (seed as i32 % t.w, seed as i32 / t.w);
        let z = t.zone(sx, sy);
        let mut node = CompNode {
            zone: z,
            bbox: (sx, sy, sx, sy),
            has_start: false,
            has_finish: false,
        };
        let mut q = VecDeque::from([seed]);
        comp[seed] = id;
        while let Some(c) = q.pop_front() {
            let (cx, cy) = (c as i32 % t.w, c as i32 / t.w);
            node.bbox.0 = node.bbox.0.min(cx);
            node.bbox.1 = node.bbox.1.min(cy);
            node.bbox.2 = node.bbox.2.max(cx);
            node.bbox.3 = node.bbox.3.max(cy);
            node.has_start |= t.cells()[c] == crate::track::START;
            node.has_finish |= t.cells()[c] == crate::track::FINISH;
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let (nx, ny) = (cx + dx, cy + dy);
                if nx < 0 || ny < 0 || nx >= t.w || ny >= t.h {
                    continue;
                }
                // diagonal spread only when both orthogonal cells are
                // passable, the corner-cut rule, applied to the graph
                if dx != 0 && dy != 0 {
                    let a = t.at(cx + dx, cy);
                    let b = t.at(cx, cy + dy);
                    if a == WALL || b == WALL {
                        continue;
                    }
                }
                let ni = t.idx(nx, ny);
                if comp[ni] == NO_COMP && t.cells()[ni] != WALL && t.zone(nx, ny) == z {
                    comp[ni] = id;
                    q.push_back(ni);
                }
            }
        }
        nodes.push(node);
    }
    // component adjacency via 4-neighbour edges between differing
    // comps, plus the crossing cells (junction mouths)
    let mut edges: Vec<HashSet<usize>> = vec![HashSet::new(); nodes.len()];
    let mut contacts: HashMap<(usize, usize), Vec<(i32, i32, i32, i32)>> =
        HashMap::new();
    for c in 0..n {
        let a = comp[c];
        if a == NO_COMP {
            continue;
        }
        let (cx, cy) = (c as i32 % t.w, c as i32 / t.w);
        for (dx, dy) in [(1, 0), (0, 1)] {
            let (nx, ny) = (cx + dx, cy + dy);
            if nx >= t.w || ny >= t.h {
                continue;
            }
            let b = comp[t.idx(nx, ny)];
            if b != NO_COMP && b != a {
                let (a, b) = (a as usize, b as usize);
                edges[a].insert(b);
                edges[b].insert(a);
                contacts
                    .entry((a.min(b), a.max(b)))
                    .or_default()
                    .push(if a < b { (cx, cy, nx, ny) } else { (nx, ny, cx, cy) });
            }
        }
    }
    let find = |want: fn(&CompNode) -> bool| -> usize {
        nodes
            .iter()
            .position(|n| want(n))
            .unwrap_or_else(|| nodes.iter().position(|n| n.zone == 0).unwrap_or(0))
    };
    RouteGraph {
        comp,
        start: find(|n| n.has_start),
        finish: find(|n| n.has_finish),
        adj: edges.into_iter().map(|s| s.into_iter().collect()).collect(),
        contacts,
        w: t.w,
        nodes,
    }
}

/// The spawn pose for probing a skeleton from its branch point: the
/// shared cell just before the first corridor component, facing into
/// the corridor's middle mouth cell. `None` when the skeleton never
/// leaves shared space.
pub fn junction_pose(g: &RouteGraph, skel: &[usize]) -> Option<(i32, i32, f32)> {
    let i = skel.iter().position(|&c| g.nodes[c].zone != 0)?;
    if i == 0 {
        return None;
    }
    let (prev, cur) = (skel[i - 1], skel[i]);
    let key = (prev.min(cur), prev.max(cur));
    let pairs = g.contacts.get(&key)?;
    let (_, y0, _, y1) = g.nodes[cur].bbox;
    let mid = (y0 + y1) as f32 / 2.0;
    // mouth cell closest to the corridor's lateral centre; the
    // corridor side of the pair is whichever belongs to comp `cur`
    let pick = pairs
        .iter()
        .map(|&(ax, ay, bx, by)| {
            let in_cur = |x: i32, y: i32| {
                g.comp[(y * g.w + x) as usize] as usize == cur
            };
            // corridor side for the lateral-centre pick, shared side
            // for the spawn cell
            let ((cx_, cy_), (px, py)) = if in_cur(bx, by) {
                ((bx, by), (ax, ay))
            } else {
                ((ax, ay), (bx, by))
            };
            ((cy_ as f32 - mid).abs(), px, py, cx_, cy_)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let (_, px, py, cx_, cy_) = pick;
    let heading = ((cy_ - py) as f32).atan2((cx_ - px) as f32);
    Some((px, py, heading))
}

/// Every simple path start-comp → finish-comp (no repeated
/// components, depth cap so the enumeration can't blow up on dense
/// graphs). Ordered by masked-track dist at the caller's option.
pub fn skeletons(g: &RouteGraph, max_depth: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    let mut path = vec![g.start];
    let mut on = HashSet::from([g.start]);
    fn dfs(
        g: &RouteGraph,
        at: usize,
        path: &mut Vec<usize>,
        on: &mut HashSet<usize>,
        out: &mut Vec<Vec<usize>>,
        max_depth: usize,
    ) {
        if path.len() > 1 && at == g.finish {
            out.push(path.clone());
            return;
        }
        if path.len() > max_depth {
            return;
        }
        for &nb in &g.adj[at] {
            // don't re-enter the start component mid-path, unless it
            // is also the finish, where it must terminate the lap
            if at != g.start && nb == g.start && nb != g.finish {
                continue;
            }
            let revisit_ok = nb == g.finish && path.len() > 1;
            if on.contains(&nb) && !revisit_ok {
                continue;
            }
            on.insert(nb);
            path.push(nb);
            dfs(g, nb, path, on, out, max_depth);
            path.pop();
            on.remove(&nb);
        }
    }
    dfs(g, g.start, &mut path, &mut on, &mut out, max_depth);
    // "stay in shared space" is a real candidate when start and
    // finish live in one component, tier-0 usually kills it
    if g.start == g.finish {
        out.push(vec![g.start]);
    }
    out
}

/// Mask a track to a skeleton: every passable cell whose component is
/// not in `keep` becomes a wall.
pub fn mask_skeleton(t: &Track, g: &RouteGraph, keep: &HashSet<usize>) -> Track {
    let mut cells = t.cells().to_vec();
    for (i, c) in cells.iter_mut().enumerate() {
        if *c != WALL && !keep.contains(&(g.comp[i] as usize)) {
            *c = WALL;
        }
    }
    Track::from_parts(t.w, t.h, cells, t.zones.clone(), t.start)
}

/// One corridor of a multi-route track: the skeleton, its label, the
/// masked track it induces, and the masked geometric distance. The
/// unit of "drive the lap a different route". A specialist policy
/// trains on `track`, and `dist` feeds the optimistic probe bound.
pub struct Corridor {
    pub label: String,
    pub skel: Vec<usize>,
    pub keep: HashSet<usize>,
    pub track: Track,
    /// Masked start→finish cell distance; `u32::MAX` = disconnected.
    pub dist: u32,
}

/// Every corridor of `t`, shortest masked distance first (geometric
/// optimism). Infeasible skeletons sort last with `dist = u32::MAX`.
pub fn corridors(t: &Track, max_depth: usize) -> Vec<Corridor> {
    let g = route_graph(t);
    let mut out: Vec<Corridor> = skeletons(&g, max_depth)
        .into_iter()
        .map(|skel| {
            let keep: HashSet<usize> = skel.iter().copied().collect();
            let track = mask_skeleton(t, &g, &keep);
            let dist = track.dist_to_finish()[track.idx(t.start.0, t.start.1)];
            Corridor {
                label: skeleton_label(&g, &skel),
                skel,
                keep,
                track,
                dist,
            }
        })
        .collect();
    out.sort_by_key(|c| c.dist);
    out
}

/// `<label>` → its corridor (ties break to the shortest masked
/// distance). Powers `--track routes:jump`-style names.
pub fn corridor_track(t: &Track, label: &str) -> Option<Corridor> {
    corridors(t, 8)
        .into_iter()
        .filter(|c| c.label == label)
        .min_by_key(|c| c.dist)
}

/// `junction_pose` backed `runup` cells into the shared approach, so a
/// probe measures the corridor *with* its entry. The sector-line
/// rule: cut far enough upstream of the branch that approach speed and
/// line are part of the measurement, not reset at the mouth.
pub fn approach_pose(
    t: &Track,
    g: &RouteGraph,
    skel: &[usize],
    runup: usize,
) -> Option<(i32, i32, f32)> {
    let (px, py, h) = junction_pose(g, skel)?;
    if runup == 0 {
        return Some((px, py, h));
    }
    let prev = skel[skel.iter().position(|&c| g.nodes[c].zone != 0)? - 1];
    let dist = t.dist_to_finish();
    let th = g.comp.len() as i32 / g.w;
    let in_prev = |x: i32, y: i32| {
        x >= 0
            && y >= 0
            && x < g.w
            && y < th
            && g.comp[(y * g.w + x) as usize] as usize == prev
    };
    // greedy uphill walk on dist_to_finish: earlier-in-the-lap cells
    // sit farther from the finish, so each step moves upstream
    let (mut cx, mut cy) = (px, py);
    for _ in 0..runup {
        let d0 = dist[t.idx(cx, cy)];
        let mut next = None;
        for (dx, dy) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ] {
            let (nx, ny) = (cx + dx, cy + dy);
            if !in_prev(nx, ny) {
                continue;
            }
            let d = dist[t.idx(nx, ny)];
            if d > d0 && next.is_none_or(|(_, _, bd)| d > bd) {
                next = Some((nx, ny, d));
            }
        }
        let Some((nx, ny, _)) = next else { break };
        (cx, cy) = (nx, ny);
    }
    Some((cx, cy, h))
}

/// Human-readable skeleton label: the corridor zones visited, in
/// order (shared zone-0 components are elided).
pub fn skeleton_label(g: &RouteGraph, skel: &[usize]) -> String {
    let mut names = vec![];
    for &c in skel {
        let z = g.nodes[c].zone;
        if z != 0 {
            names.push(
                ["?", "jump", "chicane", "loop"][z.min(3) as usize],
            );
        }
    }
    if names.is_empty() {
        "main-only".into()
    } else {
        names.join("→")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// The routes circuit yields exactly the four expected skeletons:
    /// one per corridor plus the geometrically dead shared-space one.
    #[test]
    fn routes_skeletons_cover_corridors() {
        let t = crate::course::routes_track().unwrap();
        let g = route_graph(&t);
        let skels = skeletons(&g, 8);
        let mut labels: Vec<String> = skels
            .iter()
            .map(|s| skeleton_label(&g, s))
            .collect();
        labels.sort();
        assert_eq!(labels, ["chicane", "jump", "loop", "main-only"]);
        // tier-0: only main-only is geometrically infeasible
        for s in &skels {
            let keep: HashSet<usize> = s.iter().copied().collect();
            let mt = mask_skeleton(&t, &g, &keep);
            let d = mt.dist_to_finish()[mt.idx(t.start.0, t.start.1)];
            if skeleton_label(&g, s) == "main-only" {
                assert_eq!(d, u32::MAX);
            } else {
                assert!(d != u32::MAX && d > 20, "{}: {d}", skeleton_label(&g, s));
            }
        }
    }

    #[test]
    fn corridor_track_and_approach_pose() {
        let t = crate::course::routes_track().unwrap();
        let g = route_graph(&t);
        let j = corridor_track(&t, "jump").unwrap();
        // the masked corridor walls the other bands off
        assert_eq!(j.track.at(30, 10), WALL); // chicane channel
        assert!(j.dist != u32::MAX);
        // backing the probe runup cells upstream of the junction puts
        // it farther from the finish (earlier in the lap), still in
        // shared space, still facing the corridor
        let jp = junction_pose(&g, &j.skel).unwrap();
        let ap = approach_pose(&t, &g, &j.skel, 8).unwrap();
        let dist = t.dist_to_finish();
        assert!(dist[t.idx(ap.0, ap.1)] >= dist[t.idx(jp.0, jp.1)]);
        assert_eq!(g.nodes[g.comp[(ap.1 * g.w + ap.0) as usize] as usize].zone, 0);
    }
}
