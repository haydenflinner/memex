// Browser shell for the chrono3d vertical-time slice. The rules live in
// chrono3d-model.mjs; this file is projection, input and the schedule panel.
import {
    WIDTH, HEIGHT, PLATE, GATE, GOAL, MAX_T,
    newGame, act as modelAct, timeSteps, apply as applyActions,
    positionsAt, plateHeldAt, gateOpenAt, reservationRows, cellAt, SOLUTION,
} from './chrono3d-model.mjs';

let g = newGame();
const canvas = document.getElementById('view');
const statusEl = document.getElementById('status');
const tableEl = document.getElementById('table');
const logEl = document.getElementById('log');
const cam = { yaw: -0.68, pitch: 0.54, zoom: 1.0, drag: null };

function fit() {
    const r = canvas.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(r.width * dpr));
    const h = Math.max(1, Math.round(r.height * dpr));
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    return { ctx, w: r.width, h: r.height };
}

function projector(w, h) {
    const cy = Math.cos(cam.yaw), sy = Math.sin(cam.yaw);
    const cp = Math.cos(cam.pitch), sp = Math.sin(cam.pitch);
    const cell = 54, tick = 31;
    const dist = 610;
    return (x, y, t) => {
        const X = (x - WIDTH / 2) * cell;
        const Z = (y - HEIGHT / 2) * cell;
        const Y = (t - 7.5) * tick;
        const x1 = X * cy - Z * sy;
        const z1 = X * sy + Z * cy;
        const y2 = Y * cp - z1 * sp;
        const z2 = Y * sp + z1 * cp;
        const k = cam.zoom * dist / (dist + z2);
        return [w / 2 + x1 * k, h * 0.56 - y2 * k, k];
    };
}

function line(ctx, a, b, color, width = 1, dash = []) {
    ctx.strokeStyle = color;
    ctx.lineWidth = width;
    ctx.setLineDash(dash);
    ctx.beginPath();
    ctx.moveTo(a[0], a[1]);
    ctx.lineTo(b[0], b[1]);
    ctx.stroke();
    ctx.setLineDash([]);
}

function quad(ctx, P, t, fill, stroke) {
    const q = [P(0, 0, t), P(WIDTH, 0, t), P(WIDTH, HEIGHT, t), P(0, HEIGHT, t)];
    ctx.beginPath();
    ctx.moveTo(q[0][0], q[0][1]);
    for (const p of q.slice(1)) ctx.lineTo(p[0], p[1]);
    ctx.closePath();
    if (fill) { ctx.fillStyle = fill; ctx.fill(); }
    if (stroke) { ctx.strokeStyle = stroke; ctx.lineWidth = 1; ctx.stroke(); }
}

function drawPlane(ctx, P, t, strong) {
    quad(ctx, P, t, strong ? '#22d3ee10' : '#0b102055', strong ? '#22d3ee88' : '#33415566');
    const col = strong ? '#475569aa' : '#33415544';
    for (let x = 0; x <= WIDTH; x++) line(ctx, P(x, 0, t), P(x, HEIGHT, t), col, strong ? 1.2 : 0.7);
    for (let y = 0; y <= HEIGHT; y++) line(ctx, P(0, y, t), P(WIDTH, y, t), col, strong ? 1.2 : 0.7);
    if (strong) {
        // Boundary walls on the active sheet. The board is small enough
        // that interior wall tiles would only hide the teaching path.
        for (let y = 0; y < HEIGHT; y++) for (let x = 0; x < WIDTH; x++) {
            if (cellAt(x, y) !== '#') continue;
            const q = [P(x, y, t), P(x + 1, y, t), P(x + 1, y + 1, t), P(x, y + 1, t)];
            ctx.beginPath(); ctx.moveTo(q[0][0], q[0][1]);
            for (const p of q.slice(1)) ctx.lineTo(p[0], p[1]);
            ctx.closePath(); ctx.fillStyle = '#33415588'; ctx.fill();
        }
    }
}

function segColor(id) {
    if (id === g.active) return '#22d3ee';
    return ['#e2e8f0', '#a5b4fc', '#f0abfc', '#fdba74', '#86efac'][id % 5];
}

function pillar(ctx, P, x, y, color, width = 2, from = 0, to = 16, dash = []) {
    line(ctx, P(x, y, from), P(x, y, to), color, width, dash);
}

function drawStaticColumns(ctx, P) {
    // The objects endure through time. Gate colour is a per-tick reservation
    // state, so its pillar is drawn one tick at a time rather than as one line.
    pillar(ctx, P, PLATE.x + 0.5, PLATE.y + 0.5, '#fbbf2466', 2.5);
    for (let t = 0; t < 16; t++) {
        if (plateHeldAt(g, t)) line(ctx, P(PLATE.x + 0.5, PLATE.y + 0.5, t), P(PLATE.x + 0.5, PLATE.y + 0.5, t + 1), '#fbbf24', 5);
        line(ctx, P(GATE.x + 0.5, GATE.y + 0.5, t), P(GATE.x + 0.5, GATE.y + 0.5, t + 1), gateOpenAt(g, t) ? '#4ade80aa' : '#fb718544', 3);
    }
    pillar(ctx, P, GOAL.x + 0.5, GOAL.y + 0.5, '#4ade8099', 3);
}

function drawWorldlines(ctx, P) {
    for (const s of g.segments) {
        const ts = Object.keys(s.positions).map(Number).sort((a, b) => a - b);
        if (!ts.length) continue;
        const col = segColor(s.id);
        ctx.strokeStyle = col;
        ctx.lineWidth = s.id === g.active ? 4 : 2.2;
        ctx.lineJoin = 'round';
        ctx.beginPath();
        ts.forEach((t, i) => {
            const p = s.positions[String(t)];
            const q = P(p.x + 0.5, p.y + 0.5, t);
            if (i) ctx.lineTo(q[0], q[1]); else ctx.moveTo(q[0], q[1]);
        });
        ctx.stroke();
        const first = s.positions[String(ts[0])];
        const q = P(first.x + 0.5, first.y + 0.5, ts[0]);
        ctx.fillStyle = col;
        ctx.beginPath(); ctx.arc(q[0], q[1], s.id === g.active ? 4 : 2.5, 0, 7); ctx.fill();
    }
    for (const l of g.links) {
        line(ctx, P(l.x + 0.5, l.y + 0.5, l.fromT), P(l.x + 0.5, l.y + 0.5, l.toT), '#f472b6', 2.4, [7, 5]);
    }
}

function drawPlayers(ctx, P) {
    const now = positionsAt(g, g.t);
    // Draw inactive copies first, then the active copy and its halo.
    now.sort((a, b) => (a.seg === g.active ? 1 : 0) - (b.seg === g.active ? 1 : 0));
    for (const p of now) {
        const q = P(p.x + 0.5, p.y + 0.5, g.t);
        const active = p.seg === g.active;
        const r = (active ? 8 : 5.5) * Math.max(0.65, q[2]);
        const col = segColor(p.seg);
        if (active) {
            ctx.fillStyle = '#22d3ee2a';
            ctx.beginPath(); ctx.arc(q[0], q[1], r * 2.1, 0, 7); ctx.fill();
        }
        ctx.fillStyle = col;
        ctx.beginPath(); ctx.arc(q[0], q[1], r, 0, 7); ctx.fill();
        ctx.strokeStyle = '#020617'; ctx.lineWidth = 1.5; ctx.stroke();
        ctx.fillStyle = '#020617';
        ctx.font = `700 ${Math.max(9, r)}px system-ui,sans-serif`;
        ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
        ctx.fillText(String(p.seg), q[0], q[1] + 0.5);
    }
}

function drawAxis(ctx, P, w) {
    const x = 0, y = HEIGHT;
    line(ctx, P(x, y, 0), P(x, y, 17), '#64748b', 1.2);
    ctx.fillStyle = '#94a3b8';
    ctx.font = '11px system-ui,sans-serif';
    ctx.textAlign = 'right'; ctx.textBaseline = 'middle';
    for (const t of [0, 4, 8, 12, 16]) {
        const q = P(x, y, t);
        line(ctx, [q[0] - 4, q[1]], [q[0] + 4, q[1]], '#94a3b8', 1);
        ctx.fillText(`t ${t}`, q[0] - 7, q[1]);
    }
    ctx.textAlign = 'left';
    ctx.fillText('time up = future', Math.min(w - 130, 16), 22);
}

function draw() {
    const { ctx, w, h } = fit();
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = '#070a14'; ctx.fillRect(0, 0, w, h);
    const P = projector(w, h);
    for (const t of [16, 12, 8, 4, 0]) drawPlane(ctx, P, t, false);
    drawStaticColumns(ctx, P);
    drawWorldlines(ctx, P);
    drawPlane(ctx, P, g.t, true);
    drawPlayers(ctx, P);
    drawAxis(ctx, P, w);
    if (g.won) {
        ctx.fillStyle = '#4ade80';
        ctx.font = '700 24px system-ui,sans-serif';
        ctx.textAlign = 'center';
        ctx.fillText('consistent schedule closed', w / 2, 48);
    }
}

function fmtCopies(rows) {
    if (!rows.length) return '—';
    return rows.map((p) => `${p.here ? '*' : ''}${p.seg}@(${p.x},${p.y})`).join(' ');
}

function updatePanel() {
    const hazard = /hazard|wall|dawn|horizon|absorbed/.test(g.last);
    statusEl.className = `status${g.won ? ' win' : hazard ? ' bad' : ''}`;
    statusEl.textContent = `t ${g.t} · proper ${g.proper} · copy ${g.active} — ${g.last}`;
    const rows = reservationRows(g, 0, 16).map((r) => {
        const cur = r.t === g.t ? '>' : ' ';
        const plate = r.plate ? 'P' : '·';
        const gate = r.gate ? 'open' : 'shut';
        return `${cur}${String(r.t).padStart(2, '0')}  ${plate}     ${gate.padEnd(4)}  ${fmtCopies(r.copies)}`;
    });
    tableEl.textContent = ['  t  plate gate   copies', ...rows].join('\n');
    logEl.textContent = g.log.slice(-12).map((e) => `${String(e.proper).padStart(3, ' ')}  ${e.text}`).join('\n');
}

function actAndDraw(action) {
    const ok = modelAct(g, action);
    updatePanel();
    draw();
    return ok;
}

function reset() {
    g = newGame();
    updatePanel();
    draw();
}

function keydown(ev) {
    if (ev.target instanceof HTMLInputElement || ev.target instanceof HTMLTextAreaElement || ev.metaKey || ev.ctrlKey) return;
    const k = ev.key.toLowerCase();
    let action = null;
    if (k === 'w') action = 'forward';
    else if (k === 's') action = 'back';
    else if (k === 'a') action = 'left';
    else if (k === 'd') action = 'right';
    else if (k === ' ') action = 'wait';
    if (action) {
        ev.preventDefault();
        actAndDraw(action);
        return;
    }
    if (ev.key === 'ArrowDown' || ev.key === 'ArrowUp') {
        ev.preventDefault();
        const dir = ev.key === 'ArrowDown' ? 'down' : 'up';
        timeSteps(g, dir, ev.shiftKey ? 5 : 1);
        updatePanel();
        draw();
    }
}

canvas.addEventListener('pointerdown', (ev) => {
    cam.drag = { x: ev.clientX, y: ev.clientY, yaw: cam.yaw, pitch: cam.pitch };
    canvas.setPointerCapture(ev.pointerId);
});
canvas.addEventListener('pointermove', (ev) => {
    if (!cam.drag) return;
    cam.yaw = cam.drag.yaw + (ev.clientX - cam.drag.x) * 0.008;
    cam.pitch = Math.max(-1.35, Math.min(1.35, cam.drag.pitch + (ev.clientY - cam.drag.y) * 0.008));
});
canvas.addEventListener('pointerup', () => { cam.drag = null; });
canvas.addEventListener('pointercancel', () => { cam.drag = null; });
canvas.addEventListener('wheel', (ev) => {
    ev.preventDefault();
    cam.zoom = Math.max(0.45, Math.min(2.8, cam.zoom * Math.exp(-ev.deltaY * 0.0015)));
}, { passive: false });

document.getElementById('down').addEventListener('click', () => actAndDraw('timeDown'));
document.getElementById('up').addEventListener('click', () => actAndDraw('timeUp'));
document.getElementById('wait').addEventListener('click', () => actAndDraw('wait'));
document.getElementById('reset').addEventListener('click', reset);
document.addEventListener('keydown', keydown);

window.__chrono3d = {
    state: () => g,
    act: actAndDraw,
    reset,
    apply: (xs) => { applyActions(g, xs); updatePanel(); draw(); return g; },
    positionsAt: (t) => positionsAt(g, t),
    plateHeldAt: (t) => plateHeldAt(g, t),
    gateOpenAt: (t) => gateOpenAt(g, t),
    reservationRows: (a, b) => reservationRows(g, a, b),
    solution: SOLUTION,
    camera: cam,
};

updatePanel();
requestAnimationFrame(function frame() {
    draw();
    requestAnimationFrame(frame);
});
