// chrono3d-model: the rules of the vertical-time gray-box slice.
// Pure JavaScript, no DOM: the browser shell and the node tests share it.
//
// The slice deliberately implements one small causal semantics:
// - space is a 2D lattice;
// - objective time is a third lattice axis, drawn vertically;
// - a spatial step or a wait writes the next objective tick;
// - a vertical step moves the same proper person one tick into the past
//   or future without erasing anything already written;
// - the shaft swept by vertical movement is physical: another copy of
//   the player occupying that cell at an intervening tick blocks it;
// - two copies may not coincide or swap through one another.
// The result is not time rewinding. It is additive writing into a fixed
// spacetime, with conflicts surfaced as hazards.

export const MAP = [
    '########',
    '#......#',
    '#SP..GO#',
    '#......#',
    '########',
];
export const WIDTH = MAP[0].length;
export const HEIGHT = MAP.length;
export const START = { x: 1, y: 2 };
export const PLATE = { x: 2, y: 2 };
export const GATE = { x: 5, y: 2 };
export const GOAL = { x: 6, y: 2 };
export const MAX_T = 24;

export const ACTION_DELTAS = {
    left: [-1, 0],
    right: [1, 0],
    forward: [0, -1],
    back: [0, 1],
};

const pos = (x, y) => ({ x, y });
const same = (a, b) => a.x === b.x && a.y === b.y;
const key = (t) => String(t);

export function cellAt(x, y) {
    if (x < 0 || y < 0 || x >= WIDTH || y >= HEIGHT) return '#';
    return MAP[y][x];
}

export function newGame() {
    const first = { id: 0, positions: { 0: pos(START.x, START.y) }, end: null };
    return {
        t: 0,
        pos: pos(START.x, START.y),
        active: 0,
        proper: 0,
        nextSeg: 1,
        segments: [first],
        links: [],
        won: false,
        absorbed: false,
        hazards: 0,
        last: 't 0: the first copy is at the start',
        log: [{ proper: 0, t: 0, kind: 'start', text: 'start at (1, 2), t 0' }],
    };
}

function note(g, kind, text) {
    g.last = text;
    g.log.push({ proper: g.proper, t: g.t, kind, text });
    if (g.log.length > 80) g.log.shift();
}

function hazard(g, kind, text) {
    g.hazards += 1;
    note(g, kind, text);
    return false;
}

export function segmentOf(g, id = g.active) {
    return g.segments.find((s) => s.id === id);
}

export function positionsAt(g, t) {
    const out = [];
    for (const s of g.segments) {
        const p = s.positions[key(t)];
        if (p) out.push({ seg: s.id, x: p.x, y: p.y });
    }
    return out;
}

export function occupantAt(g, x, y, t) {
    return positionsAt(g, t).find((p) => p.x === x && p.y === y) ?? null;
}

export function plateHeldAt(g, t, candidate = null) {
    if (candidate && candidate.x === PLATE.x && candidate.y === PLATE.y) return true;
    return positionsAt(g, t).some((p) => p.x === PLATE.x && p.y === PLATE.y);
}

export function gateOpenAt(g, t) {
    return plateHeldAt(g, t);
}

function writeNext(g, nx, ny) {
    const s = segmentOf(g);
    g.t += 1;
    g.proper += 1;
    g.pos = pos(nx, ny);
    s.positions[key(g.t)] = pos(nx, ny);
}

function crossingCopy(g, tx, ty, nt) {
    // A head-on swap through one cell boundary is a collision even though
    // the two endpoints are never occupied at the same tick for long.
    for (const s of g.segments) {
        if (s.id === g.active) continue;
        const before = s.positions[key(g.t)];
        const after = s.positions[key(nt)];
        if (before && after && before.x === tx && before.y === ty && after.x === g.pos.x && after.y === g.pos.y) {
            return s.id;
        }
    }
    return -1;
}

export function move(g, dir) {
    if (g.absorbed) return hazard(g, 'absorbed', 'the travelling copy has reached the goal; reset to run another schedule');
    const d = ACTION_DELTAS[dir];
    if (!d) throw new Error(`unknown move ${dir}`);
    const nx = g.pos.x + d[0], ny = g.pos.y + d[1];
    const nt = g.t + 1;
    if (nt > MAX_T) return hazard(g, 'horizon', `horizon: the slice stops at t ${MAX_T}`);
    const cell = cellAt(nx, ny);
    if (cell === '#') return hazard(g, 'wall', `wall at (${nx}, ${ny})`);
    const hit = occupantAt(g, nx, ny, nt);
    if (hit) return hazard(g, 'structural', `structural hazard: copy ${hit.seg} occupies (${nx}, ${ny}) at t ${nt}`);
    const cross = crossingCopy(g, nx, ny, nt);
    if (cross >= 0) return hazard(g, 'structural', `structural hazard: copy ${cross} swaps through you at t ${nt}`);
    if (cell === 'G' && !plateHeldAt(g, nt, pos(nx, ny))) {
        return hazard(g, 'data', `data hazard: the gate is closed at t ${nt}; no copy holds the plate then`);
    }
    writeNext(g, nx, ny);
    if (cell === 'O') {
        g.won = true;
        g.absorbed = true;
        segmentOf(g).end = { t: g.t, how: 'goal' };
        note(g, 'goal', `goal reached at t ${g.t}: the schedule closes`);
    } else {
        note(g, 'move', `${dir} to (${nx}, ${ny}), t ${g.t}`);
    }
    return true;
}

export function wait(g) {
    if (g.absorbed) return hazard(g, 'absorbed', 'the travelling copy has reached the goal; reset to run another schedule');
    const nt = g.t + 1;
    if (nt > MAX_T) return hazard(g, 'horizon', `horizon: the slice stops at t ${MAX_T}`);
    const hit = occupantAt(g, g.pos.x, g.pos.y, nt);
    if (hit) return hazard(g, 'structural', `structural hazard: copy ${hit.seg} occupies your cell at t ${nt}`);
    writeNext(g, g.pos.x, g.pos.y);
    note(g, 'wait', `wait at (${g.pos.x}, ${g.pos.y}), t ${g.t}`);
    return true;
}

export function timeStep(g, dir) {
    if (g.absorbed) return hazard(g, 'absorbed', 'the travelling copy has reached the goal; reset to run another schedule');
    if (dir !== 'up' && dir !== 'down') throw new Error(`unknown time direction ${dir}`);
    const delta = dir === 'up' ? 1 : -1;
    const nt = g.t + delta;
    if (nt < 0) return hazard(g, 'dawn', 'dawn: this slice has no recorded time below t 0');
    if (nt > MAX_T) return hazard(g, 'horizon', `horizon: the slice stops at t ${MAX_T}`);
    const hit = occupantAt(g, g.pos.x, g.pos.y, nt);
    if (hit) {
        const when = dir === 'down' ? 'below' : 'above';
        return hazard(g, 'structural', `structural hazard: copy ${hit.seg} blocks the time shaft ${when} at t ${nt}`);
    }
    const fromSeg = g.active;
    const id = g.nextSeg++;
    const link = { fromSeg, fromT: g.t, toSeg: id, toT: nt, x: g.pos.x, y: g.pos.y, dir };
    g.links.push(link);
    g.segments.push({ id, positions: { [key(nt)]: pos(g.pos.x, g.pos.y) }, end: null });
    g.active = id;
    g.t = nt;
    g.proper += 1;
    note(g, dir === 'down' ? 'down' : 'up', `${dir === 'down' ? 'down' : 'up'} one tick to t ${nt}; copy ${id} is active`);
    return true;
}

export function timeSteps(g, dir, n) {
    let moved = 0;
    for (let i = 0; i < n; i++) {
        if (!timeStep(g, dir)) break;
        moved += 1;
    }
    return moved;
}

export function act(g, action) {
    if (action === 'wait') return wait(g);
    if (action === 'timeUp') return timeStep(g, 'up');
    if (action === 'timeDown') return timeStep(g, 'down');
    return move(g, action);
}

export function apply(g, actions) {
    for (const a of actions) act(g, a);
    return g;
}

// The solved teaching line: hold the plate long enough, step out of the
// shaft, descend nine ticks, take the upper lane, and pass the gate while
// the earlier copy's reservation is still live.
export const SOLUTION = [
    'right',
    ...Array(9).fill('wait'),
    'left',
    ...Array(9).fill('timeDown'),
    'forward', 'right', 'right', 'right', 'back', 'right', 'right',
];

export function reservationRows(g, from = 0, to = 16) {
    const rows = [];
    for (let t = from; t <= to; t++) {
        const ps = positionsAt(g, t);
        rows.push({
            t,
            plate: plateHeldAt(g, t),
            gate: gateOpenAt(g, t),
            copies: ps.map((p) => ({ ...p, here: p.seg === g.active && t === g.t })),
        });
    }
    return rows;
}

export function consistentClose(g) {
    // The close used by the proof script: the active copy is absorbed in
    // the goal before the earlier copy leaves the plate and jumps down.
    return g.won && g.segments[0]?.end == null && g.links.length > 0;
}

// Orientation is grain at particle scale. Collision outcome depends on
// the arrangement, not on facing vectors alone: does each particle's face
// point toward the other contact point? The simplest honest matrix is the
// TF2-shaped 2x2 — face/face loss for the actor, actor-face/target-back
// win, target-face/actor-back loss, back/back neutral.
export function orientationOutcome(actor, target) {
    const dx = Math.sign(target.x - actor.x), dy = Math.sign(target.y - actor.y);
    const actorFaces = actor.face[0] * dx + actor.face[1] * dy > 0;
    const targetFaces = target.face[0] * -dx + target.face[1] * -dy > 0;
    if (actorFaces && targetFaces) return 'loss';
    if (actorFaces && !targetFaces) return 'win';
    if (!actorFaces && targetFaces) return 'loss';
    return 'neutral';
}
