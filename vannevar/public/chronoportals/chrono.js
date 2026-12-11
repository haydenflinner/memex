// Chronoportals in the Memex, the web build.
//
// A study of Chronoportals by Francisco Rodríguez-Fortuño
// (chronoportals.com, frarodfo.itch.io/chronoportals). This is an
// independent rewrite from the game's rules as a player sees them; it
// copies none of its code, boards or art. The same rules and the same
// solver are the Lina kit `chrono-kit` (host/web/lessons/chrono-kit.lina
// in the Memex repo). This file is a line-for-line port of that kit, so the
// two agree history for history.
//
// Rules, one click of time at a time:
// - a particle moves one cell a click, east, south, west or north;
// - a wall sends it back; a mirror turns it; the launcher, the target and
//   the edge absorb it;
// - two particles that meet head on in a cell both turn left (the HPP
//   lattice-gas collision); two in one cell moving the same way are one
//   particle counted twice, and that history is refused;
// - a portal is two faced doors: into A's face at t, out of B's face at
//   t + dt; into B at t, out of A at t - dt. A door's back and sides bounce.
// The solver walks time forward and guesses what the future sends out of
// each door to the past. Each guess has a due date; a guess not paid on
// its due date, or an arrival from the future nobody guessed, ends that
// branch. What reaches the horizon is a history that agrees with itself.
(() => {
    'use strict';

    // ---------------------------------------------------------------- model
    const DX = [1, 0, -1, 0], DY = [0, 1, 0, -1];
    const EAST = 0, SOUTH = 1, WEST = 2, NORTH = 3;
    const EMPTY = 0, WALL = 1, SLASH = 2, BACKSLASH = 3, LAUNCHER = 4, TARGET = 5, MOUTH = 6;

    function door(dt, fa, fb) { return { dt, fa, fb }; }

    function board(name, map, doors, note) {
        const rows = map.trim().split('\n').map((r) => r.trim());
        const h = rows.length;
        const w = Math.max(...rows.map((r) => r.length));
        const cells = [];
        let lx = 0, ly = 0, ld = 0, tx = -1, ty = -1;
        const ends = doors.map(() => [-1, -1, -1, -1]);
        for (let y = 0; y < h; y++) {
            for (let x = 0; x < w; x++) {
                const c = rows[y][x] ?? '.';
                let kind = EMPTY;
                if (c === '#') kind = WALL;
                if (c === '/') kind = SLASH;
                if (c === '\\') kind = BACKSLASH;
                if (c === 'o') { kind = TARGET; tx = x; ty = y; }
                const face = '>v<^'.indexOf(c);
                if (face >= 0) { kind = LAUNCHER; lx = x; ly = y; ld = face; }
                const k = 'ABCD'.indexOf(c), k2 = 'abcd'.indexOf(c);
                if (k >= 0 && k < doors.length) { kind = MOUTH + 2 * k; ends[k][0] = x; ends[k][1] = y; }
                if (k2 >= 0 && k2 < doors.length) { kind = MOUTH + 2 * k2 + 1; ends[k2][2] = x; ends[k2][3] = y; }
                cells.push(kind);
            }
        }
        const portals = doors.map((d, k) => ({ ax: ends[k][0], ay: ends[k][1], fa: d.fa, bx: ends[k][2], by: ends[k][3], fb: d.fb, dt: d.dt }));
        return withWindow({ name, note: note ?? '', w, h, cells, lx, ly, ld, tx, ty, portals, trips: 4, jinn: true });
    }

    function withWindow(b) {
        let reach = 0;
        for (const p of b.portals) reach = Math.max(reach, Math.abs(p.dt));
        return { ...b, dawn: -reach, horizon: 2 * (b.w + b.h) + reach };
    }

    const inside = (b, x, y) => x >= 0 && y >= 0 && x < b.w && y < b.h;
    const cell = (b, x, y) => (inside(b, x, y) ? b.cells[y * b.w + x] : WALL);
    const endX = (b, k, e) => (e === 0 ? b.portals[k].ax : b.portals[k].bx);
    const endY = (b, k, e) => (e === 0 ? b.portals[k].ay : b.portals[k].by);
    const face = (b, k, e) => (e === 0 ? b.portals[k].fa : b.portals[k].fb);
    const shift = (b, k, e) => (e === 0 ? b.portals[k].dt : -b.portals[k].dt);
    const backOf = (d) => (d + 2) % 4;
    const leftOf = (d) => (d + 3) % 4;
    const mirrored = (kind, d) => (kind === SLASH ? 3 - d : kind === BACKSLASH ? (d % 2 === 0 ? d + 1 : d - 1) : d);

    function start(b) {
        return { t: b.dawn - 1, ps: [], sched: [], guesses: [], trips: 0, nseg: 1, links: [], hits: [], ends: [], fail: '' };
    }
    const owed = (s) => s.guesses.reduce((n, g) => n + (g.done ? 0 : 1), 0);

    // One click forward; `picks` are the guessed exits at click s.t + 1.
    function step(b, s, picks, log) {
        const t1 = s.t + 1;
        const ps = [];
        let trips = s.trips, nseg = s.nseg, links = s.links, hits = s.hits, ends = s.ends, guesses = s.guesses;
        let fail = '';
        let sched = s.sched;
        const end = (p, x, y, how) => { if (log) ends = [...ends, { seg: p.seg, t: t1, x, y, how }]; };
        for (const p of s.ps) {
            const nx = p.x + DX[p.d], ny = p.y + DY[p.d];
            if (!inside(b, nx, ny)) { end(p, nx, ny, 'edge'); continue; }
            const kind = cell(b, nx, ny);
            if (kind === WALL) {
                ps.push({ seg: p.seg, x: p.x, y: p.y, d: backOf(p.d) });
            } else if (kind === LAUNCHER) {
                end(p, nx, ny, 'absorbed');
            } else if (kind === TARGET) {
                hits = [...hits, p.seg];
                end(p, nx, ny, 'target');
            } else if (kind >= MOUTH && p.d !== backOf(face(b, (kind - MOUTH) >> 1, (kind - MOUTH) % 2))) {
                ps.push({ seg: p.seg, x: p.x, y: p.y, d: backOf(p.d) });
            } else if (kind >= MOUTH) {
                const k = (kind - MOUTH) >> 1, e = (kind - MOUTH) % 2, out = 1 - e;
                const tau = t1 + shift(b, k, e);
                trips += 1;
                if (tau < b.dawn) {
                    end(p, nx, ny, 'dawn');
                } else if (tau > t1) {
                    end(p, nx, ny, 'portal');
                    sched = [...sched, { t: tau, k, e: out, d: face(b, k, out), from: p.seg }];
                } else {
                    end(p, nx, ny, 'portal');
                    const found = guesses.findIndex((g) => !g.done && g.k === k && g.e === out && g.t === tau);
                    if (found < 0) {
                        fail = `click ${t1}: a particle went into the past and nothing came out at click ${tau}`;
                    } else {
                        const g = guesses[found];
                        guesses = guesses.map((h, i) => (i === found ? { ...h, done: true } : h));
                        links = [...links, { from: p.seg, to: g.seg }];
                    }
                }
            } else {
                ps.push({ seg: p.seg, x: nx, y: ny, d: mirrored(kind, p.d) });
            }
        }
        const later = [];
        for (const q of sched) {
            if (q.t === t1) {
                ps.push({ seg: nseg, x: endX(b, q.k, q.e), y: endY(b, q.k, q.e), d: q.d });
                links = [...links, { from: q.from, to: nseg }];
                nseg += 1;
            } else if (q.t <= b.horizon) later.push(q);
        }
        for (const pk of picks) {
            ps.push({ seg: nseg, x: endX(b, pk.k, pk.e), y: endY(b, pk.k, pk.e), d: pk.d });
            guesses = [...guesses, { k: pk.k, e: pk.e, t: t1, d: pk.d, seg: nseg, due: t1 - shift(b, pk.k, 1 - pk.e), done: false }];
            nseg += 1;
        }
        if (t1 === 0) ps.push({ seg: 0, x: b.lx, y: b.ly, d: b.ld });
        const n = ps.length;
        const turned = [];
        for (let i = 0; i < n; i++) {
            const p = ps[i];
            let others = 0, head = false;
            for (let j = 0; j < n; j++) {
                if (j !== i && ps[j].x === p.x && ps[j].y === p.y) {
                    others += 1;
                    if (ps[j].d === p.d) fail = `click ${t1}: two particles in one place, moving the same way`;
                    if (ps[j].d === backOf(p.d)) head = true;
                }
            }
            turned.push(others === 1 && head ? { ...p, d: leftOf(p.d) } : p);
        }
        for (const g of guesses) {
            if (!g.done && g.due <= t1 && fail === '') fail = `click ${t1}: the particle that came out at click ${g.t} never went in`;
        }
        if (trips > b.trips && fail === '') fail = 'trips';
        if (t1 === b.horizon && log) for (const p of turned) ends = [...ends, { seg: p.seg, t: t1, x: p.x, y: p.y, how: 'horizon' }];
        return { t: t1, ps: turned, sched: later, guesses, trips, nseg, links, hits, ends, fail };
    }

    function candidates(b, t) {
        const out = [];
        for (let k = 0; k < b.portals.length; k++) {
            for (let e = 0; e < 2; e++) {
                const src = 1 - e, sh = shift(b, k, src);
                if (sh < 0 && t - sh <= b.horizon) {
                    const bx = endX(b, k, src) + DX[face(b, k, src)], by = endY(b, k, src) + DY[face(b, k, src)];
                    const kind = cell(b, bx, by);
                    if (inside(b, bx, by) && kind !== WALL && kind !== TARGET && kind < MOUTH) out.push({ k, e, d: face(b, k, e) });
                }
            }
        }
        return out;
    }

    function subsets(xs, most) {
        let all = [[]];
        for (const x of xs) {
            const more = [];
            for (const s of all) if (s.length < most) more.push([...s, x]);
            all = all.concat(more);
        }
        return all;
    }

    const far = (x, y, x2, y2) => Math.abs(x - x2) + Math.abs(y - y2);

    function reachable(b, s) {
        const spare = b.trips - s.trips - owed(s);
        for (const g of s.guesses) {
            if (g.done) continue;
            const src = 1 - g.e;
            const cx = endX(b, g.k, src) + DX[face(b, g.k, src)], cy = endY(b, g.k, src) + DY[face(b, g.k, src)];
            const left = g.due - 1 - s.t;
            let near = false;
            for (const p of s.ps) if (far(p.x, p.y, cx, cy) <= left) near = true;
            if (s.t < 0 && far(b.lx, b.ly, cx, cy) <= g.due - 1) near = true;
            for (const q of s.sched) if (q.t <= g.due - 1 && far(endX(b, q.k, q.e), endY(b, q.k, q.e), cx, cy) <= g.due - 1 - q.t) near = true;
            if (!near && spare > 0) {
                for (let k = 0; k < b.portals.length; k++) for (let e = 0; e < 2; e++) if (far(endX(b, k, e), endY(b, k, e), cx, cy) <= left - 1) near = true;
            }
            if (!near) return false;
        }
        return true;
    }

    function begin(b) {
        return { found: [], nodes: 0, cut: 0, stopped: false, done: false, stack: [{ s: start(b), picks: [] }] };
    }

    // `steps` more steps, depth first, empty choice first.
    function more(b, sr, steps, most = 24, budget = 2000000) {
        const goal = sr.nodes + steps;
        while (sr.stack.length > 0 && sr.nodes < goal) {
            if (sr.found.length >= most || sr.nodes >= budget) { sr.stopped = true; break; }
            const nd = sr.stack.pop();
            const s = nd.s;
            if (s.t >= b.horizon) { sr.found.push({ picks: nd.picks }); continue; }
            const spare = b.trips - s.trips - owed(s);
            const opts = subsets(candidates(b, s.t + 1), Math.max(spare, 0));
            for (let i = opts.length - 1; i >= 0; i--) {
                sr.nodes += 1;
                const c = step(b, s, opts[i], false);
                if (c.fail === 'trips') sr.cut += 1;
                else if (c.fail === '' && reachable(b, c)) sr.stack.push({ s: c, picks: [...nd.picks, opts[i]] });
            }
        }
        sr.done = sr.stopped || sr.stack.length === 0;
        return sr;
    }

    function replay(b, picks) {
        let s = start(b);
        const frames = [];
        let i = 0, fail = '';
        while (s.t < b.horizon) {
            s = step(b, s, i < picks.length ? picks[i] : [], true);
            if (s.fail !== '' && fail === '') fail = s.fail;
            frames.push(s.ps);
            i += 1;
        }
        const born = new Array(s.nseg).fill(b.dawn - 1);
        frames.forEach((f, j) => { for (const p of f) if (born[p.seg] < b.dawn) born[p.seg] = b.dawn + j; });
        const next = new Array(s.nseg).fill(-1), prev = new Array(s.nseg).fill(-1);
        for (const l of s.links) { next[l.from] = l.to; prev[l.to] = l.from; }
        const chain = new Array(s.nseg).fill(-1);
        let c = 0;
        while (c >= 0 && c < s.nseg && chain[c] < 0) { chain[c] = 0; c = next[c]; }
        let jinn = 0;
        for (let q = 0; q < s.nseg; q++) {
            if (chain[q] >= 0) continue;
            let r = q, n = 0;
            while (prev[r] >= 0 && prev[r] !== q && n <= s.nseg) { r = prev[r]; n++; }
            if (prev[r] === q) {
                jinn += 1;
                let u = q;
                while (chain[u] < 0) { chain[u] = jinn; u = next[u]; }
            }
        }
        const win = s.hits.some((h) => chain[h] === 0);
        const flying = s.ps.some((p) => chain[p.seg] === 0);
        return { frames, links: s.links, ends: s.ends, hits: s.hits, nseg: s.nseg, born, chain, next, jinn, win, flying, trips: s.trips, fail };
    }

    const histories = (b, sr) => sr.found.map((f) => replay(b, f.picks)).filter((h) => b.jinn || h.jinn === 0);

    function verdict(h) {
        const what = h.win ? 'the probe reaches the target' : h.flying ? 'the probe is still flying at the horizon' : 'the probe misses';
        const j = h.jinn === 1 ? ', with a jinn' : h.jinn > 1 ? `, with ${h.jinn} jinn` : '';
        return `${what}${j} (${h.trips === 1 ? '1 trip' : `${h.trips} trips`})`;
    }

    function summary(b, sr, hs) {
        if (hs.length === 0) {
            if (sr.stopped) return 'The search stopped at its budget before it found a history.';
            if (sr.found.length > 0) return 'Paradox: every history needs a jinn, and the jinn are switched off.';
            if (sr.cut > 0) return `No history within ${b.trips} trips. The search cut ${sr.cut} branches at the limit: raise the trips.`;
            return 'Paradox: no history agrees with itself.';
        }
        const more = sr.stopped ? ' (the list stops at 24; there are more)' : '';
        return hs.length === 1 ? 'One history.' : `${hs.length} histories${more}.`;
    }

    const at = (b, h, t) => { const i = t - b.dawn; return i >= 0 && i < h.frames.length ? h.frames[i] : []; };
    const endOf = (h, seg) => { let f = null; for (const e of h.ends) if (e.seg === seg && e.how !== 'horizon') f = e; return f; };

    // -------------------------------------------------------------- boards
    function presets() {
        return [
            board('A trip to the past', `
###########
#.........#
#>....A...#
#.........#
#.a.....o.#
#.........#
###########`, [door(-8, WEST, EAST)], 'The probe goes into door A at click 5 and comes out of door a eight clicks earlier. It reaches the target at click 3, two clicks before it left. One history: the arrival from the future was always there.'),
            board('Who started it?', `
###########
#....A....#
#.........#
#>.......a#
#.........#
#....o....#
###########`, [door(-6, SOUTH, WEST)], 'Two histories. In one the probe flies into door a and takes a trip to the future. In the other its older self comes out of a and meets it head on. Both turn left: the probe goes up into door A, back six clicks, and comes out of a as the older self that knocked it. Nobody started it.'),
            board('A ring of jinn', `
###########
#.........#
#.a...A...#
#.........#
#>.......o#
###########`, [door(-4, WEST, EAST)], 'A particle that leaves door a reaches door A four clicks later, and A sends it four clicks back. So it can come out of a at any click and be its own cause: a jinn. With jinn allowed, each click gives a history (the list stops at 24). Switch the jinn off and one history is left.'),
            board('Two doors', `
#############
#...........#
#>....A.....#
#...........#
#.a.....B...#
#...........#
#.b......o..#
#############`, [door(-5, WEST, EAST), door(-5, WEST, EAST)], 'Two portals, each five clicks into the past. The probe goes through both and reaches the target at click 8, though it entered the first door at click 5.'),
            board('The long way round', `
###########
#.........#
#....A..#.#
#>.../.a..#
#.........#
#..o......#
###########`, [door(-11, EAST, WEST)], 'A regress. Each lap sends the probe eleven clicks back and costs fourteen, so it walks forward lap by lap to the horizon. Within four trips there is no history. Raise the trip limit to six and the solver finds exactly one, five trips long.'),
        ];
    }

    // ---------------------------------------------------------------- state
    const ui = {
        boards: presets(), which: 0, b: null, sr: null, hs: [], pick: 0,
        t: -1, playing: true, last: 0, pace: 4,
        yaw: -0.65, pitch: 0.42, zoom: 1.5, drag: null,
    };

    function resolve(b) {
        ui.b = b;
        ui.sr = begin(b);
        ui.hs = [];
        ui.pick = 0;
        ui.t = Math.max(-1, b.dawn);
        renderSide();
    }

    function pickBoard(i) {
        const n = ui.boards.length;
        ui.which = ((i % n) + n) % n;
        resolve(ui.boards[ui.which]);
    }

    function edited(b, x, y) {
        const k = cell(b, x, y);
        if (k === LAUNCHER) return { ...b, ld: (b.ld + 1) % 4 };
        if (k >= MOUTH) {
            const pk = (k - MOUTH) >> 1, e = (k - MOUTH) % 2;
            return { ...b, portals: b.portals.map((p, i) => (i !== pk ? p : e === 0 ? { ...p, fa: (p.fa + 1) % 4 } : { ...p, fb: (p.fb + 1) % 4 })) };
        }
        if (k === TARGET) return b;
        const next = k === EMPTY ? SLASH : k === SLASH ? BACKSLASH : k === BACKSLASH ? WALL : EMPTY;
        return { ...b, cells: b.cells.map((c, i) => (i === y * b.w + x ? next : c)) };
    }

    function delayed(b, by) {
        if (b.portals.length === 0) return b;
        let dt = b.portals[0].dt + by;
        if (dt === 0) dt += by;
        return withWindow({ ...b, portals: b.portals.map((p, i) => (i === 0 ? { ...p, dt } : p)) });
    }

    // ---------------------------------------------------------------- views
    const COL = {
        floor: '#0b1020', grid: '#1a2338', wall: '#334155', mirror: '#e2e8f0', target: '#4ade80', launch: '#fbbf24',
        probe: '#22d3ee', jinn: '#f472b6', ghost: '#94a3b8', ink: '#e2e8f0', dim: '#94a3b8', faint: '#475569',
    };
    const PORTAL = ['#f0a03c', '#a78bfa', '#38bdf8', '#f87171'];
    const chainCol = (h, seg) => (seg < 0 || seg >= h.chain.length ? COL.ghost : h.chain[seg] === 0 ? COL.probe : h.chain[seg] > 0 ? COL.jinn : COL.ghost);
    const doorPortal = (b, x, y) => { const k = cell(b, x, y); return k >= MOUTH ? (k - MOUTH) >> 1 : 0; };

    function fit(cv) {
        const r = cv.getBoundingClientRect();
        const dpr = window.devicePixelRatio || 1;
        const w = Math.max(1, Math.round(r.width * dpr)), h = Math.max(1, Math.round(r.height * dpr));
        if (cv.width !== w || cv.height !== h) { cv.width = w; cv.height = h; }
        const g = cv.getContext('2d');
        g.setTransform(dpr, 0, 0, dpr, 0, 0);
        return { g, w: r.width, h: r.height };
    }

    function boardLayout(b, w, h) {
        const cs = Math.min(w / b.w, h / b.h);
        return { cs, ox: (w - cs * b.w) / 2, oy: (h - cs * b.h) / 2 };
    }

    // particles at fractional time t: slide between cells, fade when leaving
    function spots(b, h, t) {
        const i = Math.floor(t), f = t - i;
        const now = at(b, h, i), nxt = at(b, h, i + 1);
        const out = [];
        for (const p of now) {
            const n = nxt.find((c) => c.seg === p.seg);
            if (n && far(p.x, p.y, n.x, n.y) <= 1) out.push({ seg: p.seg, x: p.x + f * (n.x - p.x), y: p.y + f * (n.y - p.y), d: n.d, fade: 1 });
            else out.push({ seg: p.seg, x: p.x + f * 0.5 * DX[p.d], y: p.y + f * 0.5 * DY[p.d], d: p.d, fade: 1 - f });
        }
        for (const n of nxt) if (!now.some((c) => c.seg === n.seg)) out.push({ seg: n.seg, x: n.x, y: n.y, d: n.d, fade: f });
        return out;
    }

    function drawBoard() {
        const cv = document.getElementById('cp-board');
        const { g, w, h } = fit(cv);
        const b = ui.b;
        const { cs, ox, oy } = boardLayout(b, w, h);
        g.clearRect(0, 0, w, h);
        g.fillStyle = COL.floor; g.fillRect(ox, oy, cs * b.w, cs * b.h);
        for (let y = 0; y < b.h; y++) for (let x = 0; x < b.w; x++) {
            const cx = ox + cs * x, cy = oy + cs * y, k = b.cells[y * b.w + x];
            if (k === EMPTY) { g.fillStyle = COL.grid; g.fillRect(cx + cs * 0.47, cy + cs * 0.47, cs * 0.06, cs * 0.06); }
            else if (k === WALL) { g.fillStyle = COL.wall; g.fillRect(cx + 1, cy + 1, cs - 2, cs - 2); }
            else if (k === SLASH || k === BACKSLASH) {
                g.strokeStyle = COL.mirror; g.lineWidth = cs * 0.09; g.lineCap = 'round'; g.beginPath();
                if (k === SLASH) { g.moveTo(cx + cs * 0.15, cy + cs * 0.85); g.lineTo(cx + cs * 0.85, cy + cs * 0.15); }
                else { g.moveTo(cx + cs * 0.15, cy + cs * 0.15); g.lineTo(cx + cs * 0.85, cy + cs * 0.85); }
                g.stroke();
            } else if (k === TARGET) {
                g.strokeStyle = COL.target; g.lineWidth = cs * 0.08; g.beginPath(); g.arc(cx + cs / 2, cy + cs / 2, cs * 0.33, 0, 7); g.stroke();
                g.fillStyle = COL.target; g.beginPath(); g.arc(cx + cs / 2, cy + cs / 2, cs * 0.12, 0, 7); g.fill();
            } else if (k === LAUNCHER) {
                const mx = cx + cs / 2, my = cy + cs / 2, r = cs * 0.36, d = b.ld;
                g.fillStyle = COL.launch; g.beginPath();
                g.moveTo(mx + r * DX[d], my + r * DY[d]);
                g.lineTo(mx - r * 0.7 * DX[d] + r * 0.8 * DY[d], my - r * 0.7 * DY[d] + r * 0.8 * DX[d]);
                g.lineTo(mx - r * 0.7 * DX[d] - r * 0.8 * DY[d], my - r * 0.7 * DY[d] - r * 0.8 * DX[d]);
                g.closePath(); g.fill();
            } else if (k >= MOUTH) {
                const pk = (k - MOUTH) >> 1, e = (k - MOUTH) % 2, col = PORTAL[pk % 4], f = face(b, pk, e), t = cs * 0.16;
                g.fillStyle = col + '33'; g.fillRect(cx + 2, cy + 2, cs - 4, cs - 4);
                g.strokeStyle = col; g.lineWidth = 1.5; g.strokeRect(cx + 2, cy + 2, cs - 4, cs - 4);
                g.fillStyle = col;
                if (f === EAST) g.fillRect(cx + cs - t - 2, cy + 2, t, cs - 4);
                else if (f === WEST) g.fillRect(cx + 2, cy + 2, t, cs - 4);
                else if (f === SOUTH) g.fillRect(cx + 2, cy + cs - t - 2, cs - 4, t);
                else g.fillRect(cx + 2, cy + 2, cs - 4, t);
                g.fillStyle = COL.ink; g.font = `600 ${Math.round(cs * 0.42)}px system-ui, sans-serif`; g.textAlign = 'center'; g.textBaseline = 'middle';
                g.fillText(e === 0 ? 'ABCD'[pk % 4] : 'abcd'[pk % 4], cx + cs / 2, cy + cs / 2 + 1);
                if (e === 0) {
                    const dt = b.portals[pk].dt;
                    g.fillStyle = col; g.font = `600 ${Math.round(cs * 0.3)}px system-ui, sans-serif`;
                    g.fillText(dt > 0 ? `+${dt}` : `${dt}`, cx + cs / 2, cy - cs * 0.02 + (y === 0 ? cs * 1.15 : -cs * 0.12));
                }
            }
        }
        const hist = ui.hs[ui.pick];
        if (!hist) return;
        for (let back = 4; back >= 1; back--) {
            const tt = ui.t - back * 0.25;
            if (tt < b.dawn) continue;
            for (const s of spots(b, hist, tt)) {
                g.fillStyle = chainCol(hist, s.seg); g.globalAlpha = 0.3 - back * 0.06;
                g.beginPath(); g.arc(ox + cs * (s.x + 0.5), oy + cs * (s.y + 0.5), cs * (0.22 - 0.03 * back), 0, 7); g.fill();
            }
        }
        g.globalAlpha = 1;
        for (const s of spots(b, hist, ui.t)) {
            const col = chainCol(hist, s.seg), r = cs * 0.27 * (0.4 + 0.6 * s.fade);
            const mx = ox + cs * (s.x + 0.5), my = oy + cs * (s.y + 0.5);
            g.globalAlpha = 0.15; g.fillStyle = col; g.beginPath(); g.arc(mx, my, r * 1.8, 0, 7); g.fill();
            g.globalAlpha = 0.4 + 0.6 * s.fade; g.beginPath(); g.arc(mx, my, r, 0, 7); g.fill();
            g.strokeStyle = COL.floor; g.lineWidth = 2; g.beginPath(); g.moveTo(mx, my); g.lineTo(mx + r * 0.9 * DX[s.d], my + r * 0.9 * DY[s.d]); g.stroke();
            g.globalAlpha = 1;
        }
    }

    // The spacetime diagram in 3D: the board lies at dawn, time goes up.
    // Drag to turn it, wheel or pinch to zoom, double-click to reset.
    function drawSpacetime() {
        const cv = document.getElementById('cp-spacetime');
        const { g, w, h } = fit(cv);
        g.clearRect(0, 0, w, h);
        g.fillStyle = '#070a14'; g.fillRect(0, 0, w, h);
        const b = ui.b, hist = ui.hs[ui.pick];
        const span = b.horizon - b.dawn;
        const tk = Math.max(b.w, b.h) * 1.1 / span; // height of one click, in cells
        const cx0 = b.w / 2, cz0 = b.h / 2, cy0 = (span * tk) / 2;
        const cyaw = Math.cos(ui.yaw), syaw = Math.sin(ui.yaw), cp = Math.cos(ui.pitch), sp = Math.sin(ui.pitch);
        const dist = Math.max(b.w, b.h, span * tk) * 1.8;
        const scale = Math.min(w, h) * 1.25 * ui.zoom;
        // board (x, y) at time t → screen
        const P = (x, y, t) => {
            const X = x - cx0, Z = y - cz0, Y = (t - b.dawn) * tk - cy0;
            const x1 = X * cyaw - Z * syaw, z1 = X * syaw + Z * cyaw;
            const y2 = Y * cp - z1 * sp, z2 = Y * sp + z1 * cp;
            const k = scale / (dist + z2);
            return [w / 2 + x1 * k, h / 2 - y2 * k];
        };
        const line = (a, c, col, lw, dash) => { g.strokeStyle = col; g.lineWidth = lw; g.setLineDash(dash || []); g.beginPath(); g.moveTo(a[0], a[1]); g.lineTo(c[0], c[1]); g.stroke(); g.setLineDash([]); };
        const quad = (t, fill, stroke) => {
            const q = [P(0, 0, t), P(b.w, 0, t), P(b.w, b.h, t), P(0, b.h, t)];
            g.beginPath(); g.moveTo(...q[0]); for (const p of q.slice(1)) g.lineTo(...p); g.closePath();
            if (fill) { g.fillStyle = fill; g.fill(); }
            if (stroke) { g.strokeStyle = stroke; g.lineWidth = 1; g.stroke(); }
        };
        quad(b.dawn, COL.floor, COL.faint);
        // floor: walls, mirrors; pillars over the doors and the target; t = 0
        for (let y = 0; y < b.h; y++) for (let x = 0; x < b.w; x++) {
            const k = b.cells[y * b.w + x];
            if (k === WALL) {
                const q = [P(x + 0.1, y + 0.1, b.dawn), P(x + 0.9, y + 0.1, b.dawn), P(x + 0.9, y + 0.9, b.dawn), P(x + 0.1, y + 0.9, b.dawn)];
                g.fillStyle = COL.wall; g.beginPath(); g.moveTo(...q[0]); for (const p of q.slice(1)) g.lineTo(...p); g.closePath(); g.fill();
            } else if (k === SLASH) line(P(x + 0.15, y + 0.85, b.dawn), P(x + 0.85, y + 0.15, b.dawn), COL.mirror, 2);
            else if (k === BACKSLASH) line(P(x + 0.15, y + 0.15, b.dawn), P(x + 0.85, y + 0.85, b.dawn), COL.mirror, 2);
            else if (k >= MOUTH || k === TARGET || k === LAUNCHER) {
                const col = k === TARGET ? COL.target : k === LAUNCHER ? COL.launch : PORTAL[((k - MOUTH) >> 1) % 4];
                line(P(x + 0.5, y + 0.5, b.dawn), P(x + 0.5, y + 0.5, b.horizon), col + '55', k >= MOUTH ? 3 : 1.5);
                if (k >= MOUTH) {
                    const pk = (k - MOUTH) >> 1, e = (k - MOUTH) % 2, top = P(x + 0.5, y + 0.5, b.horizon);
                    g.fillStyle = col; g.font = '600 13px system-ui, sans-serif'; g.textAlign = 'center';
                    g.fillText(e === 0 ? 'ABCD'[pk % 4] : 'abcd'[pk % 4], top[0], top[1] - 6);
                }
            }
        }
        quad(0, null, '#ffffff22');
        // the time axis on one corner
        const a0 = P(0, b.h, b.dawn), a1 = P(0, b.h, b.horizon);
        line(a0, a1, COL.faint, 1);
        g.fillStyle = COL.dim; g.font = '12px system-ui, sans-serif'; g.textAlign = 'right';
        for (const tt of [b.dawn, 0, b.horizon]) { const p = P(0, b.h, tt); g.fillText(`t ${tt}`, p[0] - 6, p[1] + 4); }
        if (!hist) return;
        // the jumps through the doors, dashed, in their portal's colour
        for (const l of hist.links) {
            const e = endOf(hist, l.from);
            if (!e) continue;
            let first = null;
            for (let j = 0; j < hist.frames.length && !first; j++) for (const p of hist.frames[j]) if (p.seg === l.to) { first = { t: b.dawn + j, x: p.x, y: p.y }; break; }
            if (!first) continue;
            line(P(e.x + 0.5, e.y + 0.5, e.t), P(first.x + 0.5, first.y + 0.5, first.t), PORTAL[doorPortal(b, e.x, e.y) % 4], 2, [6, 5]);
        }
        // the worldlines
        const wl = Array.from({ length: hist.nseg }, () => []);
        hist.frames.forEach((f, j) => { for (const p of f) wl[p.seg].push([b.dawn + j, p.x, p.y]); });
        wl.forEach((pts, seg) => {
            if (!pts.length) return;
            const e = endOf(hist, seg);
            if (e) pts.push([e.t, e.x, e.y]);
            g.strokeStyle = chainCol(hist, seg); g.lineWidth = 3; g.lineJoin = 'round'; g.beginPath();
            pts.forEach((p, i) => { const q = P(p[1] + 0.5, p[2] + 0.5, p[0]); if (i) g.lineTo(q[0], q[1]); else g.moveTo(q[0], q[1]); });
            g.stroke();
            if (e && e.how === 'target') { const q = P(e.x + 0.5, e.y + 0.5, e.t); g.fillStyle = COL.target; g.beginPath(); g.arc(q[0], q[1], 5, 0, 7); g.fill(); }
        });
        // the present: a sheet that moves up with t, and the particles on it
        quad(ui.t, '#22d3ee12', '#22d3ee88');
        for (const s of spots(b, hist, ui.t)) {
            const q = P(s.x + 0.5, s.y + 0.5, ui.t);
            g.fillStyle = chainCol(hist, s.seg); g.beginPath(); g.arc(q[0], q[1], 5, 0, 7); g.fill();
            g.strokeStyle = '#000'; g.lineWidth = 1; g.stroke();
        }
    }

    // The timeline: one row a piece in the order the particle lives them.
    function lives(h) {
        const out = [];
        const probe = [];
        let c = 0;
        while (c >= 0 && probe.length <= h.nseg) { probe.push(c); c = h.next[c]; }
        out.push(probe);
        for (let j = 1; j <= h.jinn; j++) {
            const f = h.chain.indexOf(j);
            if (f < 0) continue;
            const ring = [];
            let c2 = f;
            do { ring.push(c2); c2 = h.next[c2]; } while (c2 !== f && ring.length <= h.nseg);
            out.push(ring);
        }
        return out;
    }

    function drawTimeline() {
        const cv = document.getElementById('cp-timeline');
        const { g, w, h } = fit(cv);
        g.clearRect(0, 0, w, h);
        g.fillStyle = '#0f172a'; g.fillRect(0, 0, w, h);
        const b = ui.b, hist = ui.hs[ui.pick];
        const span = b.horizon - b.dawn, lx = 70, lw = w - 82;
        const tx = (t) => lx + (lw * (t - b.dawn)) / span;
        g.fillStyle = COL.dim; g.font = '11px system-ui, sans-serif'; g.textAlign = 'center';
        for (const t of [b.dawn, 0, b.horizon]) g.fillText(`${t}`, tx(t), h - 4);
        g.strokeStyle = COL.faint; g.lineWidth = 1; g.beginPath(); g.moveTo(tx(0), 4); g.lineTo(tx(0), h - 16); g.stroke();
        if (hist) {
            const ls = lives(hist);
            const rows = ls.reduce((n, l) => n + l.length, 0);
            const rh = Math.min(22, (h - 24) / Math.max(1, rows));
            let row = 0;
            ls.forEach((l, li) => {
                const col = li === 0 ? COL.probe : COL.jinn;
                g.fillStyle = col; g.textAlign = 'left'; g.font = '12px system-ui, sans-serif';
                g.fillText(li === 0 ? 'probe' : `jinn ${li}`, 6, 6 + rh * row + rh * 0.7);
                const first = row;
                l.forEach((seg, pi) => {
                    const yy = 6 + rh * row;
                    const a = hist.born[seg], e = endOf(hist, seg), z = e ? e.t : b.horizon;
                    g.fillStyle = col + 'cc'; g.fillRect(tx(a), yy + rh * 0.2, Math.max(2, tx(z) - tx(a)), rh * 0.6);
                    if (pi + 1 < l.length || li > 0) {
                        const nx = l[(pi + 1) % l.length];
                        const ny = pi + 1 < l.length ? yy + rh : 6 + rh * first;
                        g.strokeStyle = e ? PORTAL[doorPortal(b, e.x, e.y) % 4] : COL.dim; g.lineWidth = 1.5; g.setLineDash([4, 3]);
                        g.beginPath(); g.moveTo(tx(z), yy + rh * 0.5); g.lineTo(tx(hist.born[nx]), ny + rh * 0.5); g.stroke(); g.setLineDash([]);
                    }
                    row++;
                });
            });
        }
        g.strokeStyle = '#ffffffaa'; g.lineWidth = 1.5; g.beginPath(); g.moveTo(tx(ui.t), 2); g.lineTo(tx(ui.t), h - 14); g.stroke();
    }

    // ---------------------------------------------------------------- side
    const $ = (id) => document.getElementById(id);

    function shortLine(h) {
        const what = h.win ? 'reaches the target' : h.flying ? 'still flying at the horizon' : 'misses';
        const j = h.jinn === 1 ? ' · a jinn' : h.jinn > 1 ? ` · ${h.jinn} jinn` : '';
        return `${what}${j} · ${h.trips === 1 ? '1 trip' : `${h.trips} trips`}`;
    }

    function renderSide() {
        const b = ui.b;
        $('cp-boards').querySelectorAll('button').forEach((bt, i) => bt.setAttribute('aria-pressed', String(i === ui.which)));
        $('cp-note').textContent = b.note;
        $('cp-jinn').checked = b.jinn;
        $('cp-trips').value = String(b.trips);
        $('cp-dt').textContent = b.portals.length ? `${b.portals[0].dt > 0 ? '+' : ''}${b.portals[0].dt}` : '–';
        $('cp-time').min = String(b.dawn);
        $('cp-time').max = String(b.horizon);
        const sr = ui.sr;
        $('cp-summary').textContent = sr.done ? summary(b, sr, ui.hs) : `Searching… ${sr.nodes} branches`;
        $('cp-searched').textContent = sr.done ? `${sr.nodes.toLocaleString()} branches searched${sr.cut ? `, ${sr.cut} cut at the trip limit` : ''}.` : '';
        const list = $('cp-list');
        list.replaceChildren(...ui.hs.map((h, i) => {
            const li = document.createElement('li');
            const bt = document.createElement('button');
            bt.type = 'button';
            bt.className = h.jinn > 0 ? 'jinn' : '';
            bt.setAttribute('aria-pressed', String(i === ui.pick));
            bt.innerHTML = `<span class="n">${i + 1}</span><span class="m">${h.win ? '✓' : '·'}</span> `;
            bt.append(document.createTextNode(shortLine(h)));
            bt.title = verdict(h);
            bt.addEventListener('click', () => { ui.pick = i; renderSide(); });
            li.append(bt);
            return li;
        }));
        $('cp-play').textContent = ui.playing ? 'Pause' : 'Play';
    }

    function frame(now) {
        const dt = ui.last ? Math.min(0.1, (now - ui.last) / 1000) : 0;
        ui.last = now;
        if (!ui.sr.done) {
            more(ui.b, ui.sr, 20000);
            if (ui.sr.done) ui.hs = histories(ui.b, ui.sr);
            renderSide();
        }
        if (ui.playing && ui.hs.length) {
            ui.t += ui.pace * dt;
            if (ui.t > ui.b.horizon) ui.t = ui.b.dawn;
        }
        $('cp-time').value = String(Math.floor(ui.t));
        $('cp-click').textContent = String(Math.floor(ui.t));
        drawBoard();
        drawSpacetime();
        drawTimeline();
        requestAnimationFrame(frame);
    }

    function wire() {
        const bs = $('cp-boards');
        ui.boards.forEach((b, i) => {
            const bt = document.createElement('button');
            bt.type = 'button';
            bt.textContent = b.name;
            bt.addEventListener('click', () => pickBoard(i));
            bs.append(bt);
        });
        $('cp-jinn').addEventListener('change', () => {
            ui.b = { ...ui.b, jinn: $('cp-jinn').checked };
            if (ui.sr.done) ui.hs = histories(ui.b, ui.sr);
            ui.pick = 0;
            renderSide();
        });
        $('cp-trips').addEventListener('change', () => resolve({ ...ui.b, trips: Number($('cp-trips').value) }));
        $('cp-dt-down').addEventListener('click', () => resolve(delayed(ui.b, -1)));
        $('cp-dt-up').addEventListener('click', () => resolve(delayed(ui.b, 1)));
        $('cp-reset').addEventListener('click', () => pickBoard(ui.which));
        $('cp-play').addEventListener('click', () => { ui.playing = !ui.playing; renderSide(); });
        $('cp-back').addEventListener('click', () => { ui.playing = false; ui.t = Math.max(ui.b.dawn, Math.ceil(ui.t) - 1); renderSide(); });
        $('cp-fwd').addEventListener('click', () => { ui.playing = false; ui.t = Math.min(ui.b.horizon, Math.floor(ui.t) + 1); renderSide(); });
        $('cp-time').addEventListener('input', () => { ui.playing = false; ui.t = Number($('cp-time').value); renderSide(); });
        const board = $('cp-board');
        board.addEventListener('click', (ev) => {
            const r = board.getBoundingClientRect();
            const { cs, ox, oy } = boardLayout(ui.b, r.width, r.height);
            const x = Math.floor((ev.clientX - r.left - ox) / cs), y = Math.floor((ev.clientY - r.top - oy) / cs);
            if (x >= 0 && y >= 0 && x < ui.b.w && y < ui.b.h) resolve(edited(ui.b, x, y));
        });
        const st = $('cp-spacetime');
        st.addEventListener('pointerdown', (ev) => { ui.drag = { x: ev.clientX, y: ev.clientY, yaw: ui.yaw, pitch: ui.pitch }; st.setPointerCapture(ev.pointerId); });
        st.addEventListener('pointermove', (ev) => {
            if (!ui.drag) return;
            ui.yaw = ui.drag.yaw + (ev.clientX - ui.drag.x) * 0.008;
            ui.pitch = Math.max(-1.45, Math.min(1.45, ui.drag.pitch + (ev.clientY - ui.drag.y) * 0.008));
        });
        st.addEventListener('pointerup', () => { ui.drag = null; });
        st.addEventListener('pointercancel', () => { ui.drag = null; });
        st.addEventListener('wheel', (ev) => { ev.preventDefault(); ui.zoom = Math.max(0.4, Math.min(4, ui.zoom * Math.exp(-ev.deltaY * 0.0015))); }, { passive: false });
        st.addEventListener('dblclick', () => { ui.yaw = -0.65; ui.pitch = 0.42; ui.zoom = 1.5; });
        document.addEventListener('keydown', (ev) => {
            if (ev.target instanceof HTMLInputElement || ev.target instanceof HTMLSelectElement || ev.metaKey || ev.ctrlKey) return;
            if (ev.key === ' ') { ev.preventDefault(); ui.playing = !ui.playing; }
            else if (ev.key === 'ArrowRight') { ui.playing = false; ui.t = Math.min(ui.b.horizon, Math.floor(ui.t) + 1); }
            else if (ev.key === 'ArrowLeft') { ui.playing = false; ui.t = Math.max(ui.b.dawn, Math.ceil(ui.t) - 1); }
            else if (ev.key === 'ArrowDown') { ev.preventDefault(); ui.pick = Math.min(ui.hs.length - 1, ui.pick + 1); }
            else if (ev.key === 'ArrowUp') { ev.preventDefault(); ui.pick = Math.max(0, ui.pick - 1); }
            else if (ev.key >= '1' && ev.key <= '9' && Number(ev.key) <= ui.hs.length) ui.pick = Number(ev.key) - 1;
            else if (ev.key === 'j') { $('cp-jinn').click(); return; }
            else if (ev.key === 'n') { pickBoard(ui.which + 1); return; }
            else if (ev.key === 'p') { pickBoard(ui.which - 1); return; }
            else return;
            renderSide();
        });
        pickBoard(0);
        requestAnimationFrame(frame);
    }

    // a hook for the page's own test script: the model without the page
    window.__chrono = { board, door, presets, begin, more, histories, replay, summary, verdict, ui, EAST, SOUTH, WEST, NORTH };
    if (document.getElementById('cp-board')) wire();
})();
