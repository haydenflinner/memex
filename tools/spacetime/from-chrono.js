// Enumeration of possible executions, on a small real system: the
// Chronoportals solver (vannevar/public/chronoportals/chrono.js, the port
// of the Nina kit chrono-kit). The solver walks time forward and, at each
// click, guesses what the future sends out of each door to the past. Each
// guess is a branch point; a branch dies when a guess is not paid or a
// rule is broken, and lives when it reaches the horizon. That search tree
// is the list of every execution the board allows, so it becomes a trace
// with one worldline per branch, forked from its parent at the click it
// split.
//
// The adapter runs the deployed solver's own functions (it loads the
// model section of chrono.js into a sandbox), records the tree with its
// own depth-first walk, and checks the walk against the solver's `more`:
// same histories, same node count. That check is the replay.
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { TraceBuilder } from './trace.js';

export function loadSolver(path) {
    const src = readFileSync(path, 'utf8');
    const a = src.indexOf('    // ---------------------------------------------------------------- model');
    const b = src.indexOf('    // ---------------------------------------------------------------- state');
    if (a < 0 || b < 0) throw new Error(`${path}: the model section markers moved`);
    const body = src.slice(a, b);
    const names = ['presets', 'begin', 'more', 'step', 'start', 'candidates', 'subsets', 'reachable', 'owed', 'replay', 'histories', 'verdict', 'summary'];
    const ctx = vm.createContext({});
    return vm.runInContext(`(() => { 'use strict';\n${body}\nreturn { ${names.join(', ')} }; })()`, ctx);
}

// r[impl spacetime.enumerate]
export function searchTrace(S, boardIndex, { most = 24, budget = 200000, trips } = {}) {
    let b = S.presets()[boardIndex];
    if (trips !== undefined) b = { ...b, trips };
    const tb = new TraceBuilder({
        trace: `chrono-search-${boardIndex}`,
        title: `Every execution of "${b.name}" (Chronoportals solver, trip limit ${b.trips})`,
        clock: 'logical',
        determinism: 'replayable',
        source: { kind: 'chrono-solver', code: 'vannevar/public/chronoportals/chrono.js', board: b.name, trips: b.trips, jinn: b.jinn },
    });
    // The same walk as `more`: a stack, depth first, empty choice first.
    // Each stack entry carries the worldline it lives on and its last event.
    let lanes = 0;
    const newLane = (label) => tb.worldline(`b${lanes++}`, label, 'branch');
    const root = newLane('dawn');
    const stack = [{ s: S.start(b), picks: [], w: root, last: tb.add({ t: b.dawn - 1, w: root, kind: 'dawn', mark: 'accept', entity: 'search', label: 'the search starts at dawn', data: { class: 'Chronoportals search, first history' } }) }];
    let nodes = 0, cut = 0;
    const found = [];
    const deaths = {};
    while (stack.length > 0) {
        if (found.length >= most || nodes >= budget) break;
        const nd = stack.pop();
        const s = nd.s;
        if (s.t >= b.horizon) {
            const h = S.replay(b, nd.picks);
            found.push({ picks: nd.picks });
            tb.add({ t: s.t + 0.5, w: nd.w, kind: 'history', mark: 'evidence', entity: 'search', parents: [nd.last], label: `history ${found.length}: ${S.verdict(h)}`, data: { n: found.length, jinn: h.jinn, win: h.win, trips: h.trips } });
            continue;
        }
        const spare = b.trips - s.trips - S.owed(s);
        const opts = S.subsets(S.candidates(b, s.t + 1), Math.max(spare, 0));
        const kids = [];
        for (let i = opts.length - 1; i >= 0; i--) {
            nodes += 1;
            const c = S.step(b, s, opts[i], false);
            const why = c.fail === 'trips' ? 'trip limit' : c.fail !== '' ? c.fail.replace(/^click -?\d+: /, '') : !S.reachable(b, c) ? 'a guess can no longer be paid in time' : '';
            if (c.fail === 'trips') cut += 1;
            kids.push({ c, pick: opts[i], why, i });
        }
        // The first live child (the empty choice, pushed last, popped
        // first) continues this worldline; every other child forks a new
        // one, and a child that dies at birth is a short dead worldline.
        const alive = kids.filter((k) => k.why === '');
        const branching = kids.length > 1;
        if (branching) {
            nd.last = tb.add({ t: s.t + 0.75, w: nd.w, kind: 'branch', mark: 'branch', entity: 'search', parents: [nd.last], label: `click ${s.t + 1}: ${kids.length} choices, ${alive.length} live`, data: { choices: kids.length, live: alive.length } });
        }
        const pickText = (p) => (p.length === 0 ? 'nothing comes out' : p.map((g) => `out of ${'ABCD'[g.k]}${g.e ? "'" : ''}`).join(' and '));
        const pushed = [];
        for (const k of kids) {
            const keep = k.i === 0 && k.why === '';
            const w = keep ? nd.w : newLane(`click ${s.t + 1}: ${pickText(k.pick)}`);
            if (k.why !== '') {
                (deaths[k.why] ??= 0);
                deaths[k.why] += 1;
                tb.add({ t: s.t + 1, w, kind: 'dies', mark: 'fail', entity: 'search', parents: [nd.last], label: `click ${s.t + 1} (${pickText(k.pick)}): ${k.why}`, data: { why: k.why } });
            } else {
                const last = tb.add({ t: s.t + 1, w, kind: 'click', entity: 'search', parents: keep ? [nd.last] : [nd.last], label: `click ${s.t + 1}: ${pickText(k.pick)}`, data: { guesses: k.pick.length, particles: k.c.ps.length } });
                pushed.push({ s: k.c, picks: [...nd.picks, k.pick], w, last, i: k.i });
            }
        }
        // `more` pushes from the last option to the first, so the first
        // option is on top: push in the same order.
        pushed.sort((x, y) => y.i - x.i);
        for (const p of pushed) stack.push(p);
    }
    const sr = S.more(b, S.begin(b), budget, most, budget);
    const same = sr.nodes === nodes && sr.found.length === found.length && JSON.stringify(sr.found.map((f) => f.picks)) === JSON.stringify(found.map((f) => f.picks));
    tb.header.enumeration = { histories: found.length, nodes, cut, deaths, solver: { nodes: sr.nodes, histories: sr.found.length, cut: sr.cut }, same_as_solver: same };
    return tb.build();
}
