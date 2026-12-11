// Eval world's Places as spacetime, and levels compiled from Nina code.
//
// A Place (host/web/evalworld/place-kit.lina) is a level written as
// text: `at X Y +` for a machine, `at X Y in a 2` for a source, `at X Y
// out sum` for a sink, and for each take its length, waypoints and
// carries. A take is a stored plan: a hand that loops every `len` frames
// and, in each carry, presses one thing at frame a and lets go on another
// at frame b. The eval world's physics steps the same way on every
// machine, so the plan decides the run.
//
// `placeTrace` draws that plan as spacetime without running the sim:
// each hand and each thing is a worldline, a carry is a cause from the
// thing pressed to the hand to the thing let go on, and the values are
// worked out along the way (2 and 3 into `+` give 5). The trace is
// `planned`: what the stored plan will do, derived from its text. A run
// of the sim that records the same events is what would make it
// `replayable`; that is not done here.
//
// `compileExpr` goes the other way: a Nina arithmetic expression
// (numbers, + - * /, brackets) becomes a Place whose one take evaluates
// it, operand by operand, and drops the answer in a sink: a level
// generated from Nina code. The layout follows the shipped starting
// Place (`START` in host/web/evalworld/eval-world.lina); the levels are
// not yet checked in the running sim.
import { TraceBuilder } from './trace.js';

export function parsePlace(text) {
    const things = { machine: [], source: [], sink: [] };
    const takes = [];
    let bar = null;
    for (const line of text.split('\n')) {
        const w = line.trim().split(/\s+/).filter(Boolean);
        if (w.length === 0) continue;
        const n = (i) => Number(w[i]) || 0;
        if (w[0] === 'bar') bar = n(1);
        else if (w[0] === 'at' && w.length >= 4) {
            const [x, y] = [n(1), n(2)];
            if (w[3] === 'in') things.source.push({ x, y, name: w[4] ?? '', value: w.slice(5).join(' ') });
            else if (w[3] === 'out') things.sink.push({ x, y, name: w[4] ?? '' });
            else things.machine.push({ x, y, op: w.slice(3).join(' ') });
        } else if (w[0] === 'take' && w.length >= 3) takes.push({ len: n(1), mode: w[2], way: [], carries: [] });
        else if (takes.length && w[0] === 'way' && w.length >= 4) takes.at(-1).way.push({ at: n(1), x: n(2), y: n(3) });
        else if (takes.length && w[0] === 'carry' && w.length >= 9) {
            const un = (s) => (s === '-' ? '' : s);
            takes.at(-1).carries.push({ a: n(1), b: n(2), from: un(w[3]), to: un(w[6]) });
        }
    }
    return { bar, things, takes };
}

// The operators the base machines run, and the eval-world page's own
// `#[machine]` functions this adapter can work out (others give `?`).
const OPS = {
    '+': (a, b) => a + b, '-': (a, b) => a - b, '*': (a, b) => a * b, '/': (a, b) => (b === 0 ? NaN : a / b),
    double: (a) => 2 * a, hyp: (a, b) => Math.hypot(a, b),
    greet: (n) => `hello, ${n}`, majority: (a, b, c) => (a && b) || (b && c) || (a && c),
};

// A source's typed value as the game reads it (`read_val` in eval-kit):
// a quoted word is text, true and false are bits, else a number.
const readVal = (v) => {
    const t = String(v ?? '').trim();
    if (t.length >= 2 && t.startsWith('"') && t.endsWith('"')) return t.slice(1, -1);
    if (t === 'true' || t === 'false') return t === 'true';
    return Number(t);
};

// r[impl spacetime.adapt.place]
export function placeTrace(text, { trace = 'place', title = 'An eval-world Place', laps = 2, source = {} } = {}) {
    const P = parsePlace(text);
    const tb = new TraceBuilder({
        trace, title, clock: 'logical', determinism: 'planned',
        source: { kind: 'evalworld-place', code: 'host/web/evalworld/place-kit.lina', ...source },
    });
    const label = (kind, i) => {
        const t = P.things[kind]?.[i];
        if (!t) return `${kind}:${i}`;
        return kind === 'machine' ? `machine ${t.op}` : kind === 'source' ? `source ${t.name} = ${t.value}` : `sink ${t.name}`;
    };
    // Worldlines: the sources on the left, the machines, the sinks, then a hand per take.
    for (const kind of ['source', 'machine', 'sink']) P.things[kind].forEach((_, i) => tb.worldline(`${kind}:${i}`, label(kind, i), kind === 'machine' ? 'process' : 'service'));
    P.takes.forEach((_, k) => tb.worldline(`hand:${k + 1}`, `hand ${k + 1} (take ${k + 1})`, 'lane'));
    const last = new Map();     // worldline -> its last event id
    const inbox = new Map();    // machine -> values received this lap
    const held = new Map();     // machine -> its output value
    const events = [];
    // Gather every carry of every lap, then add them in frame order so
    // several hands interleave as they would in the world.
    P.takes.forEach((tk, k) => {
        if (tk.mode === 'mute') return;
        for (let lap = 0; lap < laps; lap++) for (const c of tk.carries) events.push({ k, lap, c, at: lap * tk.len + c.a, end: lap * tk.len + c.b });
    });
    events.sort((x, y) => x.at - y.at || x.k - y.k);
    let sunk = 0;
    const lapsSeen = new Set();
    for (const { k, lap, c, at, end } of events) {
        const hand = `hand:${k + 1}`;
        const entity = `lap ${lap + 1}`;
        const lapKey = `${hand}#${lap}`;
        if (!lapsSeen.has(lapKey)) {
            lapsSeen.add(lapKey);
            // Each lap of a take is a run of the same plan: it accepts again,
            // so the measure reads per lap. A loop is the take replaying.
            last.set(hand, tb.add({
                t: lap * P.takes[k].len, w: hand, kind: lap === 0 ? 'start' : 'loop', mark: 'accept', entity,
                parents: [last.get(hand)].filter(Boolean),
                label: lap === 0 ? `take ${k + 1} starts: the stored plan begins` : `take ${k + 1} loops: lap ${lap + 1}, the same plan again`,
                data: { class: 'eval-world Place, take start to sink', len: P.takes[k].len, lap: lap + 1 },
            }));
        }
        // What the pressed thing gives up.
        const [fk, fi] = c.from.split(':');
        let value = null;
        if (fk === 'source') value = readVal(P.things.source[+fi]?.value);
        if (fk === 'machine') {
            value = held.get(c.from) ?? null;
            if (!held.has(c.from)) inbox.set(c.from, []); // an op this adapter cannot run: `?`
        }
        const give = c.from ? tb.add({ t: at, w: c.from, kind: 'gives', entity, label: `${label(fk, +fi)} gives ${fmt(value)}`, data: { value } }) : null;
        if (c.from) last.set(c.from, give);
        const press = tb.add({ t: at, w: hand, kind: 'press', entity, parents: [give, last.get(hand)].filter(Boolean), label: `presses ${c.from || 'nothing'} (frame ${c.a})`, data: { frame: c.a, from: c.from } });
        const release = tb.add({ t: end, w: hand, kind: 'release', entity, parents: [press], label: `lets go on ${c.to || 'nothing'} (frame ${c.b})`, data: { frame: c.b, to: c.to, value } });
        last.set(hand, release);
        const [tk2, ti] = c.to.split(':');
        if (tk2 === 'machine') {
            const box = inbox.get(c.to) ?? [];
            box.push(value);
            inbox.set(c.to, box);
            const m = P.things.machine[+ti];
            let out = null;
            const fn = m && OPS[m.op];
            if (fn && box.length === fn.length) {
                out = fn(...box);
                held.set(c.to, out);
                inbox.set(c.to, []);
            }
            last.set(c.to, tb.add({ t: end + 0.5, w: c.to, kind: out === null ? 'takes-input' : 'computes', entity, parents: [release], label: out === null ? `${label('machine', +ti)} takes ${fmt(value)}` : `${label('machine', +ti)} takes ${fmt(value)} and computes ${fmt(out)}`, data: { value, out } }));
        } else if (tk2 === 'sink') {
            sunk++;
            last.set(c.to, tb.add({ t: end + 0.5, w: c.to, kind: 'sinks', entity, mark: 'evidence', parents: [release], label: `${label('sink', +ti)} holds ${fmt(value)}`, data: { value } }));
        }
    }
    tb.header.plan = { takes: P.takes.length, laps, sunk, bar: P.bar };
    return tb.sortCausal().build();
}

const fmt = (v) => (v === null || v === undefined || Number.isNaN(v) ? '?'
    : typeof v === 'string' || typeof v === 'boolean' ? String(v) : String(+Number(v).toFixed(6)));

// ------------------------------------------------------------- the compiler

// A Nina expression: numbers, words in quotes, true and false, + - * /,
// brackets, calls of `#[machine]` functions (`hyp(3, 4)`, `greet("world")`),
// the usual precedence, left to right. A leaf is `{ lit }`, the text a
// source types (`3`, `"world"`, `true`). A Place line splits at spaces, so
// a quoted word may not hold one.
export function parseExpr(src) {
    const toks = src.match(/"[^"\s]*"|\d+(?:\.\d+)?|[A-Za-z_][A-Za-z0-9_]*|[-+*/(),]/g) ?? [];
    if (toks.join('') !== src.replace(/\s+/g, '')) throw new Error(`not an expression this compiler takes: ${src}`);
    let i = 0;
    const peek = () => toks[i];
    const atom = () => {
        const t = toks[i++];
        if (t === '(') { const e = sum(); if (toks[i++] !== ')') throw new Error('missing )'); return e; }
        if (t !== undefined && /^\d/.test(t)) return { lit: String(Number(t)) };
        if (t !== undefined && t.startsWith('"')) return { lit: t };
        if ((t === 'true' || t === 'false') && toks[i] !== '(') return { lit: t };
        // A call of a `#[machine]` function: eval world makes it a machine.
        if (t !== undefined && /^[A-Za-z_]/.test(t) && toks[i] === '(') {
            i++;
            const args = [];
            if (toks[i] !== ')') { args.push(sum()); while (toks[i] === ',') { i++; args.push(sum()); } }
            if (toks[i++] !== ')') throw new Error('missing ) after arguments');
            return { op: t, args };
        }
        throw new Error(`unexpected ${t ?? 'end'}`);
    };
    const prod = () => { let e = atom(); while (peek() === '*' || peek() === '/') { const op = toks[i++]; e = { op, args: [e, atom()] }; } return e; };
    const sum = () => { let e = prod(); while (peek() === '+' || peek() === '-') { const op = toks[i++]; e = { op, args: [e, prod()] }; } return e; };
    const e = sum();
    if (i !== toks.length) throw new Error(`unexpected ${toks[i]}`);
    return e;
}

// r[impl spacetime.level.compile]
// The Place for an expression: one source per number along the top, one
// machine per operator (deeper operators to the left), a sink, and one
// take whose carries evaluate the tree in post-order.
export function compileExpr(src) {
    // `check E == V`: the level computes E; its sink is named for the
    // check and the note says what it must hold.
    const want = checkWant(src);
    if (want) return compileExpr(want.expr).replace('out answer', 'out check') + `\nnote the check wants ${want.shows} in the sink`;
    const tree = parseExpr(src);
    const sources = [], machines = [];
    const depthOf = (e) => (e.lit !== undefined ? 0 : 1 + Math.max(0, ...e.args.map(depthOf)));
    const maxDepth = depthOf(tree);
    const name = (i) => String.fromCharCode(97 + (i % 26)) + (i >= 26 ? Math.floor(i / 26) : '');
    // Number the nodes: sources left to right, machines in post-order.
    const walk = (e) => {
        if (e.lit !== undefined) { e.ref = `source:${sources.length}`; sources.push(e); return; }
        for (const a of e.args) walk(a);
        e.ref = `machine:${machines.length}`;
        machines.push(e);
    };
    walk(tree);
    sources.forEach((s, i) => { s.x = 200 + i * 100; s.y = 240; });
    const perDepth = new Map();
    machines.forEach((m) => {
        const d = depthOf(m);
        const k = perDepth.get(d) ?? 0;
        perDepth.set(d, k + 1);
        // 300 px between columns: a 220 px gap let a hanging ball touch
        // the machine it passed (found in the sim). Depth 1 stays at 520.
        m.x = 520 + (d - 1) * 300;
        m.y = 420 + k * 160;
    });
    const sink = { x: 520 + (maxDepth - 1) * 300 + 320, y: 600 };
    // Where the hand presses and lets go, as the starting Place does it:
    // a source at its centre, a machine's output on its right, a machine's
    // input on its left, a sink from above.
    const pressAt = (e) => (e.lit !== undefined ? [e.x, e.y] : [e.x + 60, e.y]);
    const dropAt = (m) => [m.x - 80, m.y - 4];
    const way = [], carries = [];
    let t = 0;
    // A carry out of a machine waits 10 frames for it to compute and takes
    // 50; a carry of a source's value takes 55. Both reach their target 40
    // frames in, as the starting Place's hand does.
    // A machine's input port catches a ball carried over it (found by
    // running level 1 in the sim: the 4 meant for the lower `+` fell into
    // the upper one). A carry whose straight path passes another machine's
    // port within 50 px goes round: down out of its row, left to a lane
    // 80 px before the drop, along the lane, then in.
    const ports = () => machines.map((m) => ({ m, at: dropAt(m) }));
    const near = (a, b, p) => {
        const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        const k = Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy || 1)));
        // A carried ball hangs below the hand and lags it, so the clearance
        // is generous: 110 px from a port the hand did not mean.
        return Math.hypot(a[0] + k * dx - p[0], a[1] + k * dy - p[1]) < 110;
    };
    // The ball rides the hand on a spring. Over a long carry at the
    // starting Place's pace it lags, then overshoots or falls short when
    // let go (found in the sim: a 480 px carry missed its sink). So a hand
    // travels at most 6.5 px a frame and, past 300 px, holds 15 frames
    // longer before it lets go. Carries up to 300 px keep the starting
    // Place's 40-frame pace, so `2 + 3` still compiles to it.
    const carry = (from, fromXY, to, toPos, dropXY) => {
        const fromMachine = from.lit === undefined;
        if (fromMachine) t += 10;
        const blocked = ports().some(({ m, at }) => m !== to && m !== from && near(fromXY, dropXY, at));
        // The detour: down (or up) to the gutter at y 320, under the sources
        // and over the machines, along it to a lane 80 px before the drop,
        // then down the lane and in.
        const lane = dropXY[0] - 80, low = 320;
        // From a machine the hand first steps 80 px right, into the gap
        // between columns, so it does not climb past its own column's ports.
        const out = fromMachine ? [[fromXY[0] + 80, fromXY[1]], [fromXY[0] + 80, low]] : [[fromXY[0], low]];
        const path = blocked ? [fromXY, ...out, [lane, low], [lane, dropXY[1]], dropXY] : [fromXY, dropXY];
        const legs = path.slice(1).map((p, i) => Math.hypot(p[0] - path[i][0], p[1] - path[i][1]));
        const dist = legs.reduce((a, b) => a + b, 0);
        const travel = dist <= 300 ? 40 : Math.round(dist / 6.5);
        // A drop into the sink after a chain of machines settles 20 frames
        // more: in the sim the 21 of (1 + 2) * (3 + 4) still trailed the
        // hand by 27 px at the starting Place's hold and drifted past the
        // sink. A one-machine level keeps the starting Place's timing.
        const settle = machines.length > 1 && fromMachine ? (to === sink ? 20 : 15) : 0;
        const dur = travel + (fromMachine ? 10 : 15) + (dist > 300 ? 15 : 0) + settle;
        let along = 0;
        way.push([t, ...fromXY]);
        legs.forEach((len, i) => { along += len; way.push([t + Math.round((travel * along) / dist), ...path[i + 1]]); });
        way.push([t + dur, ...dropXY]);
        carries.push(`carry ${t} ${t + dur} ${from.ref} ${from.x} ${from.y} ${to.ref} ${toPos[0]} ${toPos[1]}`);
        t += dur + 15;
    };
    for (const m of machines) for (const child of m.args) carry(child, pressAt(child), m, [m.x, m.y], dropAt(m));
    const root = machines.at(-1) ?? null;
    if (root) {
        sink.ref = 'sink:0';
        carry(root, pressAt(root), sink, [sink.x, sink.y], [sink.x, sink.y - 100]);
    }
    const len = t + 30;
    way.push([len - 1, ...(sources[0] ? [sources[0].x, sources[0].y] : [200, 240])]);
    const lines = [`bar ${len}`];
    for (const m of machines) lines.push(`at ${m.x} ${m.y} ${m.op}`);
    sources.forEach((s, i) => lines.push(`at ${s.x} ${s.y} in ${name(i)} ${s.lit}`));
    lines.push(`at ${sink.x} ${sink.y} out answer`);
    lines.push(`take ${len} play`);
    for (const [at, x, y] of way) lines.push(`way ${at} ${x} ${y}`);
    lines.push(...carries);
    lines.push(`note compiled from the Nina expression ${src}`);
    return lines.join('\n');
}

// What a check line asks: `check E == V` wants V in the sink, and a bare
// `check E` wants true. `shows` is the sink's face: a number as the game
// prints it, a text without its quotes. Other lines give null.
export function checkWant(line) {
    const eq = line.match(/^\s*check\s+(.*?)\s*==\s*(-?\d+(?:\.\d+)?|"[^"]*"|true|false)\s*$/);
    if (eq) {
        const v = eq[2];
        const shows = v.startsWith('"') ? v.slice(1, -1) : /^-?\d/.test(v) ? String(Number(v)) : v;
        return { expr: eq[1], shows };
    }
    const bare = line.match(/^\s*check\s+([A-Za-z_][A-Za-z0-9_]*\(.*\))\s*$/);
    return bare ? { expr: bare[1], shows: 'true' } : null;
}

// r[impl spacetime.level.park]
// A page's checks as one Place, a park: each check whose expression
// calls only the page's `#[machine]` functions and arithmetic becomes a
// level, the levels stacked in rows, each with its own take, so the
// page's tests run themselves in the world. Returns the Place and the
// levels (`{ line, shows, sink: [x, y] }`) in row order; the lines it
// skips say why.
export function compilePark(pageText, { rowGap = 480 } = {}) {
    const machines = new Set([...pageText.matchAll(/#\[machine\]\s*\n\s*fn\s+([A-Za-z_][A-Za-z0-9_]*)/g)].map((m) => m[1]));
    const levels = [], skipped = [];
    for (const line of pageText.split('\n')) {
        if (!/^check\s/.test(line)) continue;
        const want = checkWant(line);
        if (!want) { skipped.push({ line, why: 'not E == value, nor a bare call' }); continue; }
        let tree;
        try { tree = parseExpr(want.expr); } catch (e) { skipped.push({ line, why: e.message }); continue; }
        const ops = [];
        const walk = (e) => { if (e.op) { ops.push(e.op); e.args.forEach(walk); } };
        walk(tree);
        const foreign = ops.find((o) => !'+-*/'.includes(o) && !machines.has(o));
        if (foreign) { skipped.push({ line, why: `${foreign} is not a #[machine] of this page` }); continue; }
        // What the sink draws: the game prints a text in quotes and a bit as 1 or 0.
        const v = line.match(/==\s*(.*?)\s*$/)?.[1] ?? 'true';
        const face = v.startsWith('"') ? v : v === 'true' || (!line.includes('==')) ? '1' : v === 'false' ? '0' : want.shows;
        levels.push({ line, shows: want.shows, face, place: compileExpr(line) });
    }
    const out = [], takes = [];
    const count = { machine: 0, source: 0, sink: 0 };
    let bar = 0, width = 0;
    levels.forEach((lv, row) => {
        const dy = row * rowGap;
        const P = lv.place.split('\n');
        const base = { ...count };
        const shift = (ref) => { const [k, n] = ref.split(':'); return `${k}:${base[k] + Number(n)}`; };
        const take = [];
        for (const l of P) {
            const w = l.split(' ');
            if (w[0] === 'bar') bar = Math.max(bar, Number(w[1]));
            else if (w[0] === 'at') {
                const kind = w[3] === 'in' ? 'source' : w[3] === 'out' ? 'sink' : 'machine';
                count[kind]++;
                width = Math.max(width, Number(w[1]));
                if (kind === 'sink') lv.sink = [Number(w[1]), Number(w[2]) + dy];
                out.push(['at', w[1], Number(w[2]) + dy, ...w.slice(3)].join(' '));
            } else if (w[0] === 'way') take.push(['way', w[1], w[2], Number(w[3]) + dy].join(' '));
            else if (w[0] === 'carry') take.push(['carry', w[1], w[2], shift(w[3]), w[4], Number(w[5]) + dy, shift(w[6]), w[7], Number(w[8]) + dy].join(' '));
            else if (w[0] === 'take') take.unshift(l);
        }
        takes.push(take, [`note row ${row + 1}: ${lv.line.trim()} (the sink must show ${lv.shows})`]);
        delete lv.place;
    });
    // Frame the whole park: the camera looks at its middle, zoomed out to fit.
    const tall = levels.length * rowGap + 200, wide = width + 200;
    const zoom = Math.min(1, 800 / tall, 1280 / wide);
    const head = [`bar ${bar}`, `cam ${Math.round(wide / 2)} ${Math.round(tall / 2 + 40)} ${zoom.toFixed(3)}`];
    const place = [...head, ...out, ...takes.flat(), 'note a park compiled from the check lines of a Nina page'].join('\n');
    return { place, levels, skipped };
}
