// The spacetime viewer. Reads execution traces (tools/spacetime/trace.js
// format) from window.SPACETIME or ./traces.json and draws each as a
// spacetime diagram: one column per worldline, time running up, causes
// as lines between columns. Spec chapter "Spacetime", requirements
// spacetime.view.*.
(() => {
    'use strict';
    const $ = (id) => document.getElementById(id);
    const cv = $('st-canvas'), ctx = cv.getContext('2d'), tip = $('st-tip');
    const MARK_TEXT = {
        accept: 'accept: the problem is taken on', claim: 'claim: the worker says done', evidence: 'evidence: checked outside the worker',
        fail: 'fail: a branch dies or a report fails', crash: 'crash: the process dies', branch: 'branch point: the run splits',
        replay: 'replay: a restart reads its log', start: 'start', end: 'end',
    };
    let T = [];           // all traces
    let P = null;         // the prepared current trace
    let cur = 0;
    let axis = 'squeeze';
    let view = { u0: 0, uw: 1, v0: -0.03, vh: 1.06 };
    let idx = 0, playing = false;
    let sel = -1, past = null, future = null, focus = null, hover = -1;
    let col = {};

    function css() {
        const s = getComputedStyle(document.documentElement);
        for (const k of ['bg', 'panel', 'ink', 'ink-2', 'muted', 'rule', 'accent', 'past', 'future', 'canvas', 'grid', 'lane', 'accept', 'claim', 'evidence', 'fail', 'branch', 'replay']) col[k] = s.getPropertyValue('--' + k).trim();
        col.crash = col.fail; col.start = col.muted; col.end = col['ink-2'];
    }

    // ------------------------------------------------------------ the model
    function prepare(tr) {
        const ev = tr.events;
        const n = ev.length;
        const index = new Map(ev.map((e, i) => [e.id, i]));
        const laneOrder = new Map();
        for (const e of ev) if (!laneOrder.has(e.w)) laneOrder.set(e.w, laneOrder.size);
        const lanes = [...laneOrder.keys()].map((id) => tr.header.worldlines.find((w) => w.id === id) ?? { id, label: id, kind: 'process' });
        const lx = ev.map((e) => laneOrder.get(e.w));
        const causes = ev.map(() => []), effects = ev.map(() => []);
        const cross = [];   // [parent, child] pairs drawn as links
        const lastOn = new Map();
        ev.forEach((e, i) => {
            const prev = lastOn.get(e.w);
            const cs = new Set(prev === undefined ? [] : [prev]);
            for (const p of e.parents ?? []) {
                const j = index.get(p);
                if (j === undefined) continue;
                cs.add(j);
                if (ev[j].w !== e.w || j !== prev) cross.push([j, i]);
            }
            for (const c of cs) { causes[i].push(c); effects[c].push(i); }
            lastOn.set(e.w, i);
        });
        const span = lanes.map(() => [Infinity, -1]);
        ev.forEach((e, i) => { const s = span[lx[i]]; if (i < s[0]) s[0] = i; if (i > s[1]) s[1] = i; });
        const P = { tr, ev, n, index, lanes, lx, causes, effects, cross, span, wall: tr.header.clock === 'wall-ms' };
        const sq = squeezed(ev);
        P.axes = { order: ev.map((_, i) => i), clock: ev.map((e) => e.t), squeeze: sq.vals };
        P.breaks = sq.breaks;
        P.meas = measures(P);
        P.entities = new Map();
        ev.forEach((e, i) => { if (e.entity) { if (!P.entities.has(e.entity)) P.entities.set(e.entity, []); P.entities.get(e.entity).push(i); } });
        return P;

        // Long idle gaps take as much height as a busy minute would: a gap
        // over the cap counts as the cap plus a little for each doubling.
        function squeezed(ev) {
            const ts = [...new Set(ev.map((e) => e.t))].sort((a, b) => a - b);
            const gaps = [];
            for (let i = 1; i < ts.length; i++) gaps.push(ts[i] - ts[i - 1]);
            const sorted = [...gaps].sort((a, b) => a - b);
            const cap = Math.max(sorted[Math.floor(sorted.length * 0.8)] ?? 1, 1e-9);
            const at = new Map();
            let acc = 0;
            const breaks = [];
            if (ts.length) at.set(ts[0], 0);
            for (let i = 1; i < ts.length; i++) {
                const g = ts[i] - ts[i - 1];
                const s = g <= cap ? g : cap * (1 + 0.6 * Math.log2(g / cap));
                if (g > cap * 4) breaks.push({ at: acc + s / 2, gap: g });
                acc += s;
                at.set(ts[i], acc);
            }
            return { vals: ev.map((e) => at.get(e.t)), breaks };
        }
    }

    function cone(i, dir) {
        const next = dir === 'past' ? P.causes : P.effects;
        const out = new Set(), st = [i];
        while (st.length) { const j = st.pop(); for (const k of next[j]) if (!out.has(k)) { out.add(k); st.push(k); } }
        return out;
    }

    // r[impl spacetime.measure.tte]
    function measures(P) {
        const by = new Map();
        P.ev.forEach((e, i) => {
            if (!e.entity || !['accept', 'claim', 'evidence'].includes(e.mark)) return;
            if (!by.has(e.entity)) by.set(e.entity, {});
            const m = by.get(e.entity);
            if (m[e.mark] === undefined) m[e.mark] = i;
        });
        const rows = [];
        for (const [entity, m] of by) {
            if (m.accept === undefined) continue;
            const a = P.ev[m.accept];
            const inPast = (j) => {
                if (j === undefined) return false;
                const seen = new Set([j]), st = [j];
                while (st.length) { const x = st.pop(); if (x === m.accept) return true; for (const k of P.causes[x]) if (!seen.has(k)) { seen.add(k); st.push(k); } }
                return false;
            };
            const row = { entity, label: a.label ?? entity, accept: m.accept, cls: a.data?.class ?? 'all' };
            if (inPast(m.claim)) { row.claim = m.claim; row.toClaim = P.ev[m.claim].t - a.t; }
            if (inPast(m.evidence)) { row.evidence = m.evidence; row.toEvidence = P.ev[m.evidence].t - a.t; row.steps = m.evidence - m.accept; }
            rows.push(row);
        }
        rows.sort((x, y) => (x.toEvidence ?? Infinity) - (y.toEvidence ?? Infinity) || (x.toClaim ?? Infinity) - (y.toClaim ?? Infinity));
        return rows;
    }

    // ------------------------------------------------------------ geometry
    function plot() {
        const r = cv.getBoundingClientRect();
        const labels = P && P.lanes.length <= 60;
        return { W: r.width, H: r.height, L: 96, R: 12, T: 12, B: labels ? 96 : 22 };
    }
    function vals() { return P.axes[axis]; }
    function vnorm() {
        const v = vals();
        let lo = Infinity, hi = -Infinity;
        for (const x of v) { if (x < lo) lo = x; if (x > hi) hi = x; }
        return { lo, hi: hi > lo ? hi : lo + 1 };
    }
    let VN = { lo: 0, hi: 1 };
    function X(lane, g) { const u = (lane + 0.5) / P.lanes.length; return g.L + ((u - view.u0) / view.uw) * (g.W - g.L - g.R); }
    function Y(val, g) { const v = (val - VN.lo) / (VN.hi - VN.lo); return g.H - g.B - ((v - view.v0) / view.vh) * (g.H - g.T - g.B); }
    function ex(i, g) { return X(P.lx[i], g); }
    function ey(i, g) { return Y(vals()[i], g); }

    // ------------------------------------------------------------ drawing
    function fmtDur(ms, wall) {
        if (!wall) return `${+ms.toFixed(2)} ticks`;
        const a = Math.abs(ms);
        if (a < 1000) return `${Math.round(ms)} ms`;
        if (a < 60e3) return `${(ms / 1000).toFixed(2)} s`;
        if (a < 3600e3) return `${(ms / 60e3).toFixed(1)} min`;
        if (a < 86400e3) return `${Math.floor(ms / 3600e3)} h ${Math.round((ms % 3600e3) / 60e3)} min`;
        return `${Math.floor(ms / 86400e3)} d ${Math.round((ms % 86400e3) / 3600e3)} h`;
    }
    function fmtWall(t, spanMs) {
        const d = new Date(t);
        const p2 = (n) => String(n).padStart(2, '0');
        const hm = `${p2(d.getHours())}:${p2(d.getMinutes())}${spanMs < 3 * 3600e3 ? ':' + p2(d.getSeconds()) : ''}`;
        return spanMs > 20 * 3600e3 ? `${d.getMonth() + 1}/${d.getDate()} ${hm}` : hm;
    }
    function markColor(e) { return col[e.mark] ?? null; }

    function draw() {
        if (!P) return;
        const dpr = window.devicePixelRatio || 1;
        const g = plot();
        if (cv.width !== Math.round(g.W * dpr) || cv.height !== Math.round(g.H * dpr)) { cv.width = Math.round(g.W * dpr); cv.height = Math.round(g.H * dpr); }
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.fillStyle = col.canvas; ctx.fillRect(0, 0, g.W, g.H);
        VN = vnorm();
        const laneW = (g.W - g.L - g.R) / P.lanes.length / view.uw;
        const r = Math.max(1.6, Math.min(5, laneW * 0.32));
        const lit = (i) => (sel < 0 || i === sel || past.has(i) || future.has(i)) && (!focus || P.ev[i].entity === focus || i === sel);
        const shown = (i) => i <= idx;
        const ent = focus ? new Set(P.entities.get(focus) ?? []) : null;

        // time grid and tick labels
        ctx.font = `11px ${getComputedStyle(document.body).getPropertyValue('--font-data') || 'monospace'}`;
        ctx.textBaseline = 'middle';
        const ticks = 8;
        const v = vals();
        const order = P.axes.order;
        for (let k = 0; k <= ticks; k++) {
            const vv = view.v0 + (k / ticks) * view.vh;
            const y = g.H - g.B - (k / ticks) * (g.H - g.T - g.B);
            ctx.strokeStyle = col.grid; ctx.lineWidth = 1;
            ctx.beginPath(); ctx.moveTo(g.L, y); ctx.lineTo(g.W - g.R, y); ctx.stroke();
            const raw = VN.lo + vv * (VN.hi - VN.lo);
            let text;
            if (axis === 'order') text = `#${Math.round(raw)}`;
            else if (axis === 'clock') text = P.wall ? fmtWall(raw, VN.hi - VN.lo) : `t ${+raw.toFixed(1)}`;
            else {
                // squeezed: label with the time of the nearest event
                let best = 0, bd = Infinity;
                for (let i = 0; i < P.n; i += Math.max(1, Math.floor(P.n / 400))) { const d = Math.abs(v[i] - raw); if (d < bd) { bd = d; best = i; } }
                text = P.wall ? fmtWall(P.ev[best].t, P.ev[P.n - 1].t - P.ev[0].t) : `t ${+P.ev[best].t.toFixed(1)}`;
            }
            if (raw >= VN.lo - 1e-9 && raw <= VN.hi + 1e-9) { ctx.fillStyle = col.muted; ctx.textAlign = 'right'; ctx.fillText(text, g.L - 6, y); }
        }
        // squeezed gaps: a break mark on the axis with the gap's length
        if (axis === 'squeeze') {
            let lastY = Infinity;
            for (const b of P.breaks) {
                const y = Y(b.at, g);
                if (y < g.T || y > g.H - g.B) continue;
                if (Math.abs(y - lastY) < 13) continue; // keep the labels apart
                lastY = y;
                ctx.strokeStyle = col.muted; ctx.lineWidth = 1;
                ctx.beginPath();
                for (let k = 0; k <= 6; k++) ctx.lineTo(g.L + k * 4, y + (k % 2 ? -3 : 3));
                ctx.stroke();
                ctx.fillStyle = col.muted; ctx.textAlign = 'left'; ctx.fillText(`+${fmtDur(b.gap, P.wall)}`, g.L + 28, y);
            }
        }
        ctx.save();
        ctx.beginPath(); ctx.rect(g.L, g.T - 6, g.W - g.L - g.R, g.H - g.T - g.B + 12); ctx.clip();
        // worldlines
        P.lanes.forEach((w, k) => {
            const [a, b] = P.span[k];
            if (b < 0) return;
            const x = X(k, g);
            if (x < g.L - 2 || x > g.W) return;
            const end = Math.min(b, idx);
            if (a > idx) return;
            ctx.strokeStyle = col.lane; ctx.globalAlpha = sel >= 0 || focus ? 0.5 : 1;
            ctx.lineWidth = w.kind === 'branch' ? 1 : laneW > 14 ? 2 : 1;
            ctx.beginPath(); ctx.moveTo(x, ey(a, g)); ctx.lineTo(x, ey(end, g)); ctx.stroke();
        });
        ctx.globalAlpha = 1;
        // causes between worldlines
        for (const [j, i] of P.cross) {
            if (!shown(i)) continue;
            const on = sel < 0 && !focus ? true : (lit(i) && lit(j));
            const x1 = ex(j, g), y1 = ey(j, g), x2 = ex(i, g), y2 = ey(i, g);
            if ((x1 < g.L && x2 < g.L) || (x1 > g.W && x2 > g.W)) continue;
            const skew = P.ev[i].t < P.ev[j].t;
            ctx.strokeStyle = skew ? col.fail : sel >= 0 && on ? (future.has(i) || i === sel && j !== sel && past.has(j) ? (future.has(i) ? col.future : col.past) : col.past) : focus && on ? col.accent : col['ink-2'];
            ctx.globalAlpha = on ? (sel >= 0 || focus ? 0.9 : Math.min(0.5, 6 / Math.sqrt(P.cross.length))) : 0.06;
            ctx.lineWidth = on && (sel >= 0 || focus) ? 1.4 : 1;
            ctx.setLineDash(skew ? [3, 3] : []);
            ctx.beginPath(); ctx.moveTo(x1, y1); ctx.lineTo(x2, y2); ctx.stroke();
        }
        ctx.setLineDash([]);
        ctx.globalAlpha = 1;
        // the measure of the focused entity: a bracket from accept to evidence
        if (focus) {
            const row = P.meas.find((m) => m.entity === focus);
            if (row) {
                const endI = row.evidence ?? row.claim;
                if (endI !== undefined) {
                    const y1 = ey(row.accept, g), y2 = ey(endI, g);
                    const x = Math.min(g.W - g.R - 4, Math.max(ex(row.accept, g), ex(endI, g)) + 14);
                    ctx.strokeStyle = row.evidence !== undefined ? col.evidence : col.claim; ctx.lineWidth = 2;
                    ctx.beginPath(); ctx.moveTo(x - 5, y1); ctx.lineTo(x, y1); ctx.lineTo(x, y2); ctx.lineTo(x - 5, y2); ctx.stroke();
                    ctx.fillStyle = ctx.strokeStyle; ctx.textAlign = 'left';
                    ctx.fillText(`${row.evidence !== undefined ? 'to evidence' : 'to claim'} ${fmtDur(row.toEvidence ?? row.toClaim, P.wall)}`, x + 4, (y1 + y2) / 2);
                }
            }
        }
        // events
        for (let i = 0; i < P.n; i++) {
            const x = ex(i, g);
            if (x < g.L - 6 || x > g.W + 6) continue;
            const y = ey(i, g);
            if (y < g.T - 8 || y > g.H - g.B + 8) continue;
            const e = P.ev[i];
            const on = lit(i);
            const vis = shown(i);
            ctx.globalAlpha = !vis ? 0.08 : on ? 1 : 0.14;
            let c = markColor(e) ?? col['ink-2'];
            if (sel >= 0 && on && !e.mark) c = i === sel ? col.accent : past.has(i) ? col.past : future.has(i) ? col.future : c;
            if (ent && ent.has(i) && !e.mark) c = col.accent;
            shape(e.mark, x, y, e.mark ? r * 1.35 : r, c);
        }
        ctx.globalAlpha = 1;
        // now: the scrub position
        if (idx < P.n - 1) {
            const y = ey(idx, g);
            ctx.strokeStyle = col.accent; ctx.lineWidth = 1; ctx.setLineDash([6, 4]);
            ctx.beginPath(); ctx.moveTo(g.L, y); ctx.lineTo(g.W - g.R, y); ctx.stroke(); ctx.setLineDash([]);
        }
        if (idx >= 0 && idx < P.n) { ctx.strokeStyle = col.accent; ctx.lineWidth = 2; ctx.beginPath(); ctx.arc(ex(idx, g), ey(idx, g), r + 5, 0, Math.PI * 2); ctx.stroke(); }
        if (sel >= 0) { ctx.strokeStyle = col.ink; ctx.lineWidth = 2; ctx.beginPath(); ctx.arc(ex(sel, g), ey(sel, g), r + 3, 0, Math.PI * 2); ctx.stroke(); }
        if (hover >= 0) { ctx.strokeStyle = col.ink; ctx.lineWidth = 1; ctx.beginPath(); ctx.arc(ex(hover, g), ey(hover, g), r + 3, 0, Math.PI * 2); ctx.stroke(); }
        ctx.restore();
        // worldline labels
        if (g.B > 30) {
            ctx.fillStyle = col['ink-2']; ctx.textAlign = 'right'; ctx.textBaseline = 'middle';
            ctx.font = `11px ${getComputedStyle(document.body).fontFamily}`;
            P.lanes.forEach((w, k) => {
                const x = X(k, g);
                if (x < g.L || x > g.W - g.R) return;
                ctx.save(); ctx.translate(x, g.H - g.B + 8); ctx.rotate(-Math.PI / 4);
                const label = w.label.length > 22 ? w.label.slice(0, 21) + '…' : w.label;
                ctx.fillStyle = sel >= 0 && P.ev[sel].w === w.id ? col.accent : col['ink-2'];
                ctx.fillText(label, 0, 0); ctx.restore();
            });
        } else {
            ctx.fillStyle = col.muted; ctx.textAlign = 'left'; ctx.textBaseline = 'middle';
            ctx.fillText(`${P.lanes.length} worldlines →`, g.L, g.H - 10);
        }
        ctx.save(); ctx.translate(12, (g.T + g.H - g.B) / 2); ctx.rotate(-Math.PI / 2); ctx.textAlign = 'center'; ctx.fillStyle = col.muted;
        ctx.fillText(axis === 'order' ? 'causal order ↑' : 'time ↑', 0, 0); ctx.restore();
    }

    function shape(mark, x, y, r, c) {
        ctx.fillStyle = c; ctx.strokeStyle = c; ctx.lineWidth = 1.5;
        ctx.beginPath();
        switch (mark) {
            case 'accept': ctx.moveTo(x, y - r); ctx.lineTo(x + r, y + r * 0.8); ctx.lineTo(x - r, y + r * 0.8); ctx.closePath(); ctx.fill(); break;
            case 'claim': ctx.rect(x - r * 0.8, y - r * 0.8, r * 1.6, r * 1.6); ctx.fill(); break;
            case 'evidence': ctx.moveTo(x, y - r * 1.2); ctx.lineTo(x + r, y); ctx.lineTo(x, y + r * 1.2); ctx.lineTo(x - r, y); ctx.closePath(); ctx.fill(); break;
            case 'fail': case 'crash': ctx.moveTo(x - r, y - r); ctx.lineTo(x + r, y + r); ctx.moveTo(x + r, y - r); ctx.lineTo(x - r, y + r); ctx.lineWidth = mark === 'crash' ? 2.5 : 1.5; ctx.stroke(); break;
            case 'branch': ctx.moveTo(x, y - r); ctx.lineTo(x + r, y); ctx.lineTo(x, y + r); ctx.lineTo(x - r, y); ctx.closePath(); ctx.stroke(); break;
            case 'replay': ctx.arc(x, y, r, 0, Math.PI * 2); ctx.lineWidth = 2; ctx.stroke(); break;
            case 'start': ctx.rect(x - r, y - 1, r * 2, 2); ctx.fill(); break;
            default: ctx.arc(x, y, r, 0, Math.PI * 2); ctx.fill();
        }
    }

    // ------------------------------------------------------------ the rail
    function esc(s) { return String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]); }
    function renderTraces() {
        $('st-traces').innerHTML = T.map((t, i) => {
            const h = t.header;
            const d = h.determinism;
            return `<button type="button" data-i="${i}" aria-pressed="${i === cur}"><span class="t">${esc(shortTitle(h))}</span><span class="n">${t.events.length} ev · ${h.worldlines.length} wl</span><span class="k"><span class="pill ${d === 'replayable' ? 'rep' : d === 'planned' ? 'plan' : 'rec'}">${esc(d.toUpperCase())}</span>${esc(h.clock === 'logical' ? 'logical clock' : 'wall clock')}</span></button>`;
        }).join('');
        for (const b of $('st-traces').querySelectorAll('button')) b.onclick = () => choose(+b.dataset.i);
    }
    function shortTitle(h) { return h.title.length > 64 ? h.title.slice(0, 63) + '…' : h.title; }

    function renderAbout() {
        const h = P.tr.header;
        const parts = [`<h2>About this trace</h2><p><b>${esc(h.title)}</b></p>`];
        const src = h.source ?? {};
        parts.push(`<p>Source: <code>${esc(src.kind ?? '?')}</code>${src.code ? ` · <code>${esc(src.code)}</code>` : ''}${src.path ? ` · <code>${esc(src.path)}</code>` : ''}</p>`);
        if (h.determinism === 'replayable') parts.push('<p>Replayable: a rerun of the system gives this trace again, with the same digest over everything but the clock.</p>');
        else if (h.determinism === 'planned') parts.push('<p>Planned: what a stored plan will do, worked out from its text without running it. The eval world steps the same way on every machine, so the plan decides the run; a recorded run of the sim would make it replayable.</p>');
        else parts.push('<p>Recorded: the trace is what happened, once. It replays as a picture; the run itself (people, models, the network) does not rerun the same way.</p>');
        if (src.expr) parts.push(`<p>Compiled from the Nina expression <code>${esc(src.expr)}</code> into the Place <code>${esc(src.place)}</code>.</p>`);
        if (h.plan) parts.push(`<p>${h.plan.takes} take, ${h.plan.laps} lap${h.plan.laps === 1 ? '' : 's'} drawn, ${h.plan.sunk} answer${h.plan.sunk === 1 ? '' : 's'} reach a sink.</p>`);
        if (h.replay) parts.push(`<p>Replay check: two runs, digests ${h.replay.equal ? '<b>equal</b>' : '<b>differ</b>'} (<code>${esc(h.replay.digest.slice(0, 12))}</code>).</p>`);
        if (h.enumeration) {
            const e = h.enumeration;
            if (e.cases) parts.push(`<p>Crash histories enumerated: <b>${e.exactly_once} of ${e.histories}</b> deliver the words exactly once.</p>`);
            else parts.push(`<p>Every execution: <b>${e.histories}</b> histor${e.histories === 1 ? 'y' : 'ies'} from <b>${e.nodes}</b> search steps; the instrumented walk ${e.same_as_solver ? 'matches the shipped solver step for step' : 'does NOT match the solver'}.</p>`);
        }
        if (h.counts) parts.push(`<p>${h.counts.tasks} tasks, ${h.counts.messages} messages, ${h.counts.reports} reports, of which ${h.counts.evidenced} name a commit that is in master.</p>`);
        if (h.skipped?.notices_without_stage_clock) parts.push(`<p>${h.skipped.notices_without_stage_clock} older notices have no stage clock and are left out.</p>`);
        $('st-about').innerHTML = parts.join('');
    }

    function renderEvent() {
        const box = $('st-ev');
        if (sel < 0) { box.innerHTML = '<h2>Event</h2><p class="st-keys">Click an event on the diagram, or a row of the measures.</p>'; return; }
        const e = P.ev[sel];
        const w = P.lanes[P.lx[sel]];
        const t0 = P.ev[0].t;
        const rows = [
            ['worldline', w.label], ['kind', e.kind], ['mark', e.mark ? MARK_TEXT[e.mark] ?? e.mark : '—'],
            ['time', P.wall ? `${new Date(e.t).toISOString().replace('T', ' ').replace('Z', ' UTC')} (+${fmtDur(e.t - t0, true)})` : `t ${e.t}`],
            ['causal past', `${past.size} events`], ['causal future', `${future.size} events`],
        ];
        if (e.entity) rows.push(['entity', e.entity]);
        for (const [k, v] of Object.entries(e.data ?? {})) rows.push([k, typeof v === 'object' ? JSON.stringify(v) : String(v)]);
        box.innerHTML = `<h2>Event ${esc(e.id)} · #${sel}</h2><div class="lbl">${esc(e.label ?? e.kind)}</div><dl>${rows.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${esc(v)}</dd>`).join('')}</dl>
          <div class="acts">${e.entity ? `<button type="button" class="b" id="st-follow" aria-pressed="${focus === e.entity}">Follow ${esc(e.entity.length > 18 ? e.entity.slice(0, 17) + '…' : e.entity)}</button>` : ''}<button type="button" class="b" id="st-here">Scrub to here</button>${(e.parents ?? []).length ? `<button type="button" class="b" id="st-cause">Go to its cause</button>` : ''}</div>`;
        const f = $('st-follow'); if (f) f.onclick = () => { focus = focus === e.entity ? null : e.entity; renderEvent(); renderMeasures(); draw(); };
        $('st-here').onclick = () => setIdx(sel);
        const c = $('st-cause'); if (c) c.onclick = () => select(P.index.get(e.parents[e.parents.length - 1]));
    }

    function renderMeasures() {
        const rows = P.meas;
        const box = $('st-meas');
        if (!rows.length) { box.innerHTML = '<h2>Time to evidence</h2><p class="st-keys">No accept mark in this trace.</p>'; return; }
        const ev = rows.filter((r) => r.toEvidence !== undefined);
        const max = Math.max(...rows.map((r) => r.toEvidence ?? r.toClaim ?? 0), 1);
        const best = ev.length ? ev[0] : null;
        const med = ev.length ? ev[Math.floor(ev.length / 2)].toEvidence : null;
        const head = `<h2>Time to evidence · ${ev.length} of ${rows.length} checked</h2><p class="st-keys">From the accept mark to the first evidence after it. ${best ? `Record <span class="wr">${fmtDur(best.toEvidence, P.wall)}</span>, median ${fmtDur(med, P.wall)}.` : 'Nothing here has evidence yet.'}</p>`;
        const list = rows.slice(0, 80).map((r) => {
            const v = r.toEvidence ?? r.toClaim;
            const kind = r.toEvidence !== undefined ? '' : 'claim';
            return `<tr data-e="${esc(r.entity)}" class="${focus === r.entity ? 'sel' : ''}"><td>${r === best ? '<span class="wr">★</span>' : ''}</td><td class="lbl" title="${esc(r.label)}">${esc(r.label.replace(/^takes: /, ''))}</td><td style="width:30%"><div class="bar ${kind}" style="width:${v === undefined ? 0 : Math.max(2, (100 * v) / max)}%"></div></td><td class="v">${v === undefined ? '—' : fmtDur(v, P.wall) + (kind ? ' (claim)' : '')}</td></tr>`;
        }).join('');
        box.innerHTML = `${head}<table>${list}</table>${rows.length > 80 ? `<p class="st-keys">${rows.length - 80} more.</p>` : ''}`;
        for (const tr of box.querySelectorAll('tr')) tr.onclick = () => {
            const ent = tr.dataset.e;
            focus = focus === ent ? null : ent;
            const row = P.meas.find((m) => m.entity === ent);
            if (focus && row) select(row.evidence ?? row.claim ?? row.accept, true); else { renderMeasures(); draw(); }
        };
    }

    // r[impl spacetime.measure.tte]
    // World records: the least time to evidence in each class, across
    // every trace, with the class's count and median beside it.
    function renderRecords() {
        const by = new Map();
        T.forEach((t, ti) => {
            const rows = t._meas ?? (t._meas = measures(prepare(t)));
            const wall = t.header.clock === 'wall-ms';
            for (const r of rows) {
                if (r.toEvidence === undefined) continue;
                const v = wall ? r.toEvidence : r.steps;
                if (!by.has(r.cls)) by.set(r.cls, { cls: r.cls, wall, vals: [], best: null });
                const c = by.get(r.cls);
                c.vals.push(v);
                if (!c.best || v < c.best.v) c.best = { v, ti, entity: r.entity, label: r.label };
            }
        });
        const fmt = (c, v) => (c.wall ? fmtDur(v, true) : `${v} steps`);
        const lines = [...by.values()].map((c) => {
            const vs = [...c.vals].sort((a, b) => a - b);
            const med = vs[Math.floor(vs.length / 2)];
            return `<div><span>${esc(c.cls)}<br><span class="st-keys">${c.vals.length} run${c.vals.length === 1 ? '' : 's'} · median ${fmt(c, med)} · <a href="#${esc(T[c.best.ti].header.trace.replace(/[^A-Za-z0-9-]/g, '-'))}" data-ti="${c.best.ti}" data-e="${esc(c.best.entity)}">${esc(c.best.label.replace(/^takes: /, '').slice(0, 48))}</a></span></span><b>${fmt(c, c.best.v)}</b></div>`;
        });
        $('st-records').innerHTML = `<h2>World records · least time to evidence</h2>${lines.join('')}<p class="st-keys">Wall-clock classes compare in time; a search compares in steps. A claim never counts.</p>`;
        for (const a of $('st-records').querySelectorAll('a')) a.onclick = (ev) => {
            ev.preventDefault();
            if (+a.dataset.ti !== cur) choose(+a.dataset.ti);
            const row = P.meas.find((m) => m.entity === a.dataset.e);
            focus = a.dataset.e;
            if (row) select(row.evidence ?? row.accept, true);
        };
    }

    function renderLegend() {
        $('st-legend').innerHTML = ['accept', 'claim', 'evidence', 'branch', 'crash', 'replay', 'fail'].map((m) => `<span><i style="background:var(--${m === 'crash' ? 'fail' : m})"></i>${esc(MARK_TEXT[m].split(':')[0])}</span>`).join('') +
            '<span><i style="background:var(--past)"></i>causal past</span><span><i style="background:var(--future)"></i>causal future</span><span><i style="background:var(--fail);height:2px"></i>dashed red: clock skew</span>';
    }

    // ------------------------------------------------------------ actions
    function choose(i) {
        cur = Math.max(0, Math.min(T.length - 1, i));
        P = prepare(T[cur]);
        axis = P.wall ? 'squeeze' : 'clock';
        $('st-axis').value = axis;
        view = { u0: 0, uw: 1, v0: -0.03, vh: 1.06 };
        sel = -1; past = new Set(); future = new Set(); focus = null; hover = -1;
        $('st-scrub').max = String(P.n - 1);
        setIdx(P.n - 1, true);
        renderTraces(); renderAbout(); renderEvent(); renderMeasures();
        try { history.replaceState(null, '', '#' + T[cur].header.trace.replace(/[^A-Za-z0-9-]/g, '-')); } catch { /* sandboxed */ }
        draw();
    }
    function setIdx(i, quiet) {
        idx = Math.max(0, Math.min(P.n - 1, i));
        $('st-scrub').value = String(idx);
        const e = P.ev[idx];
        $('st-now').textContent = `${idx + 1} / ${P.n} · ${P.wall ? fmtDur(e.t - P.ev[0].t, true) : 't ' + e.t}`;
        if (!quiet) draw();
    }
    function select(i, keepFocus) {
        if (i === undefined || i < 0) { sel = -1; past = new Set(); future = new Set(); }
        else { sel = i; past = cone(i, 'past'); future = cone(i, 'future'); }
        if (!keepFocus && sel >= 0 && focus && P.ev[sel].entity !== focus) focus = null;
        renderEvent(); renderMeasures(); draw();
    }
    function nearest(mx, my) {
        const g = plot();
        let best = -1, bd = 12 * 12;
        for (let i = 0; i < P.n; i++) {
            const dx = ex(i, g) - mx; if (dx > 12 || dx < -12) continue;
            const dy = ey(i, g) - my; const d = dx * dx + dy * dy;
            if (d < bd) { bd = d; best = i; }
        }
        return best;
    }

    // r[impl spacetime.view.scrub]
    let drag = null;
    cv.addEventListener('pointerdown', (ev) => { cv.setPointerCapture(ev.pointerId); drag = { x: ev.offsetX, y: ev.offsetY, u0: view.u0, v0: view.v0, moved: false }; });
    cv.addEventListener('pointermove', (ev) => {
        const g = plot();
        if (drag) {
            const dx = ev.offsetX - drag.x, dy = ev.offsetY - drag.y;
            if (Math.abs(dx) + Math.abs(dy) > 3) drag.moved = true;
            view.u0 = drag.u0 - (dx / (g.W - g.L - g.R)) * view.uw;
            view.v0 = drag.v0 + (dy / (g.H - g.T - g.B)) * view.vh;
            draw(); return;
        }
        const i = nearest(ev.offsetX, ev.offsetY);
        if (i !== hover) { hover = i; draw(); }
        if (i >= 0) {
            const e = P.ev[i];
            tip.hidden = false;
            tip.innerHTML = `<b>${esc(e.kind)}</b> · ${esc(P.lanes[P.lx[i]].label)}<br>${esc(e.label ?? '')}<br><span style="color:var(--muted)">${P.wall ? esc(fmtWall(e.t, 0)) + ' · +' + fmtDur(e.t - P.ev[0].t, true) : 't ' + e.t}</span>`;
            const r = cv.getBoundingClientRect();
            const left = Math.min(ev.offsetX + 14, r.width - tip.offsetWidth - 6);
            const top = ev.offsetY + 14 + tip.offsetHeight > r.height ? ev.offsetY - tip.offsetHeight - 10 : ev.offsetY + 14;
            tip.style.left = `${Math.max(4, left)}px`; tip.style.top = `${Math.max(4, top)}px`;
        } else tip.hidden = true;
    });
    cv.addEventListener('pointerup', (ev) => {
        if (drag && !drag.moved) select(nearest(ev.offsetX, ev.offsetY));
        drag = null;
    });
    cv.addEventListener('pointerleave', () => { tip.hidden = true; if (hover >= 0) { hover = -1; draw(); } });
    cv.addEventListener('dblclick', () => { view = { u0: 0, uw: 1, v0: -0.03, vh: 1.06 }; draw(); });
    cv.addEventListener('wheel', (ev) => {
        ev.preventDefault();
        const g = plot();
        const k = Math.exp(ev.deltaY * 0.0015);
        if (ev.shiftKey || Math.abs(ev.deltaX) > Math.abs(ev.deltaY)) {
            const kk = ev.shiftKey ? k : Math.exp(ev.deltaX * 0.0015);
            const u = view.u0 + ((ev.offsetX - g.L) / (g.W - g.L - g.R)) * view.uw;
            view.uw = Math.min(1.2, Math.max(0.002, view.uw * kk));
            view.u0 = u - ((ev.offsetX - g.L) / (g.W - g.L - g.R)) * view.uw;
        } else {
            const vv = view.v0 + ((g.H - g.B - ev.offsetY) / (g.H - g.T - g.B)) * view.vh;
            view.vh = Math.min(1.3, Math.max(0.0005, view.vh * k));
            view.v0 = vv - ((g.H - g.B - ev.offsetY) / (g.H - g.T - g.B)) * view.vh;
        }
        draw();
    }, { passive: false });

    $('st-scrub').addEventListener('input', (e) => setIdx(+e.target.value));
    $('st-back').onclick = () => setIdx(idx - 1);
    $('st-fwd').onclick = () => setIdx(idx + 1);
    $('st-axis').onchange = (e) => { axis = e.target.value; draw(); };
    function play(on) {
        playing = on;
        $('st-play').textContent = on ? 'Pause' : 'Play';
        $('st-play').setAttribute('aria-pressed', String(on));
        if (on && idx >= P.n - 1) setIdx(0);
        if (on) requestAnimationFrame(tick);
    }
    let lastTick = 0;
    function tick(now) {
        if (!playing) return;
        const per = Math.max(1, Math.ceil(P.n / 900));
        if (now - lastTick > 16) { lastTick = now; if (idx >= P.n - 1) { play(false); return; } setIdx(idx + per); }
        requestAnimationFrame(tick);
    }
    $('st-play').onclick = () => play(!playing);
    document.addEventListener('keydown', (e) => {
        if (e.target.closest && e.target.closest('input, select, textarea')) return;
        if (e.key === ' ') { e.preventDefault(); play(!playing); }
        else if (e.key === 'ArrowRight') { e.preventDefault(); setIdx(idx + 1); }
        else if (e.key === 'ArrowLeft') { e.preventDefault(); setIdx(idx - 1); }
        else if (e.key === 'Escape') { focus = null; select(-1); }
    });
    window.addEventListener('resize', () => draw());
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    mq.addEventListener?.('change', () => { css(); draw(); });
    new MutationObserver(() => { css(); draw(); }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });

    async function boot() {
        css();
        let data = window.SPACETIME;
        if (!data) {
            try { data = await (await fetch('traces.json')).json(); } catch (e) { $('st-about').innerHTML = `<h2>No traces</h2><p>traces.json did not load: ${esc(e.message)}</p>`; return; }
        }
        T = data.traces;
        renderLegend();
        renderRecords();
        const want = location.hash.slice(1);
        const i = T.findIndex((t) => t.header.trace.replace(/[^A-Za-z0-9-]/g, '-') === want);
        choose(i >= 0 ? i : 0);
    }
    window.addEventListener('hashchange', () => {
        const i = T.findIndex((t) => t.header.trace.replace(/[^A-Za-z0-9-]/g, '-') === location.hash.slice(1));
        if (i >= 0 && i !== cur) choose(i);
    });
    boot();
})();
