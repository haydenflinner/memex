// The wave turbulence chapter (lessons/applied/wave-turbulence.memex),
// end to end in a real browser: the page boots and its kit checks pass,
// the game card runs, the simulation advances in time, the spectrum
// pane is redrawn from the live field, a press on the spectrum pumps a
// band, a press on the field drops a packet, a slider drag changes the
// dissipation and the l key flips the sign of λ, all with no console errors.
//
//     node e2e/wave_turbulence_try.js           (boots its own vite)
//     LIT_BASE=http://127.0.0.1:5191/ node e2e/wave_turbulence_try.js

import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const own = process.env.LIT_BASE ? null : await serve();
const BASE = process.env.LIT_BASE ?? own.base;
const SHOT = process.env.WAVE_SHOT ?? '/tmp/wave-turbulence.png';

const results = [];
const ok = (name, cond, detail = '') => {
    console.log(`  … ${cond ? 'ok' : 'FAIL'} ${name}`);
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    return cond;
};

// Infra noise every e2e filters: the local health probes, WebGPU in headless.
const NOISE = /WebGPU|webgpu|favicon|7347|__diff\/health|pkg-lite is stale|ERR_CONNECTION_REFUSED/i;

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    console.log('  … booted');
    // The dev boot mints the bundle in the background; opening the page
    // before it is listed would mint a blank page under its name.
    await driver.waitForBundle({ names: ['wave-turbulence'], timeout: 240000 });
    await driver.eval(`__lit.openPage('wave-turbulence')`, true, 120000);
    await driver.waitForPage('wave-turbulence', { timeout: 120000 });
    console.log('  … page open');
    // A dev-server build error (often a stale generated wasm package that
    // another lane's source change needs) draws an overlay over the page
    // that eats every press. Name it instead of failing on the pokes.
    const overlay = await driver.eval(`(() => { const o = document.querySelector('vite-error-overlay'); return o ? (o.shadowRoot?.querySelector('.message')?.textContent ?? 'overlay').slice(0, 300) : null })()`);
    if (!ok('no vite build-error overlay', !overlay, overlay)) throw new Error('vite error overlay: ' + overlay);
    const L = (e, a = false) => driver.eval(e, a);

    // 1. the page compiles and the kit's checks pass
    await driver.waitFor('__lit.report && (__lit.report.summary || __lit.report.compileError)', {
        timeout: 60000,
        label: 'page report',
    });
    const rep = await L('({ err: __lit.report.compileError, sum: __lit.report.summary, bad: (__lit.report.results || []).filter(r => !r.ok).map(r => r.name) })');
    ok('page compiles', !rep.err, rep.err);
    ok('page checks all pass', rep.bad.length === 0 && /checks ok/.test(rep.sum ?? ''), `${rep.sum} ${rep.bad.join(', ')}`);

    // 2. the game card runs
    await L('__lit.game.on() || __lit.game.start()', true);
    await driver.waitFor('__lit.game.frames() > 10', { timeout: 30000, label: 'game running' });
    ok('game card runs', true);

    const PRIMS = '((__lit.game.rep() || {}).prims || [])';
    const texts = () => L(`${PRIMS}.filter(p => p.text).map(p => p.text)`);
    const readout = async () => {
        const ts = await texts();
        const num = (re) => {
            for (const t of ts) {
                const m = t.match(re);
                if (m) return Number(m[1]);
            }
            return NaN;
        };
        return {
            t: num(/^t = ([0-9.]+)/),
            ms: num(/([0-9.]+) ms\/frame/),
            N: num(/wave action N = ([0-9.]+)/),
            knu: num(/k_ν ≈ ([0-9]+)/),
            slope: num(/^slope (-?[0-9.]+)/),
            lam: ts.find((t) => /^λ = /.test(t)) ?? '',
            note: ts.find((t) => /^(pumped|drained|packet at|kick:|reseeded)/.test(t)) ?? '',
            texts: ts,
        };
    };
    // The spectrum's averaged curve: the bright path (stroke_w 2) with one
    // point per k = 1 .. n/3 (85 points; modes past the dealias cut are not drawn).
    const spectrum = () =>
        L(`(() => { const p = ${PRIMS}.find(p => p.kind === 'path' && p.stroke_w === 2 && p.points.length === 85); return p ? p.points : null })()`);

    const r0 = await readout();
    await elapse(2500, 'let the field step');
    const r1 = await readout();
    ok('simulation time advances', r1.t > r0.t + 1, `t ${r0.t} → ${r1.t}`);
    ok('frame time readout present', Number.isFinite(r1.ms), JSON.stringify(r1.texts.slice(0, 12)));
    const s0 = await spectrum();
    ok('spectrum path drawn (85 points)', !!s0, 'no 85-point path');
    await elapse(1500, 'the spectrum moves with the field');
    const s1 = await spectrum();
    const moved = s0 && s1 && s0.some((p, i) => JSON.stringify(p) !== JSON.stringify(s1[i]));
    ok('spectrum updates from the live field', !!moved);

    // The card sits below the fold in the document; fullscreen puts the
    // whole field on screen, so g2s lands every press on the canvas.
    await L('__lit.game.fs() || __lit.game.fullscreen()');
    await elapse(800, 'the fullscreen layout settles');

    // Pause, so each poke's effect is exact rather than raced against
    // the cascade: a paused frame still recomputes the instantaneous
    // spectrum and ψ(x) from the coefficients, it only stops time.
    await driver.key(' ');
    await driver.waitFor(`${PRIMS}.some(p => p.text === 'paused')`, { timeout: 5000, label: 'paused' });
    ok('space pauses', true);
    const tP = (await readout()).t;
    await elapse(500, 'paused frames pass');
    ok('time stands still while paused', (await readout()).t === tP);
    const pathOf = (w, n) => L(`(() => { const p = ${PRIMS}.find(p => p.kind === 'path' && p.stroke_w === ${w} && p.points.length === ${n}); return p ? p.points : null })()`);

    // 3. press the spectrum pane near its top at k ≈ 30: the band is set
    // to that level, so n(30) in the instantaneous spectrum jumps
    const kx = 60 + (Math.log10(30) / Math.log10(128)) * 580;
    const [px, py] = await L(`__lit.game.g2s(${kx}, 400)`);
    const inst0 = await pathOf(1, 85);
    await driver.mouse('mousePressed', px, py, { button: 'left', clickCount: 1 });
    await driver.mouse('mouseReleased', px, py, { button: 'left', clickCount: 1 });
    await elapse(400, 'a frame lands the press');
    const r2 = await readout();
    ok('spectrum press pumps a band', /^pumped k ≈ (2[6-9]|3[0-4])/.test(r2.note), r2.note);
    const inst1 = await pathOf(1, 85);
    // k = 30 is index 29 (the path starts at k = 1); y grows down in game
    // coords, so a band that rises gets a smaller y
    ok('pumped band rises in the drawn spectrum', inst0 && inst1 && inst1[29][1] < inst0[29][1] - 20,
        `${JSON.stringify(inst0?.[29])} → ${JSON.stringify(inst1?.[29])}`);

    // 4. press the field pane at game x = 350: a packet lands there. The
    // pane rescales when max|ψ| grows, so fit the scale ratio on points
    // far from the press (where the packet is below e^-8) and require
    // the residual to peak at the press.
    const f0 = await pathOf(2, 256);
    const [fx, fy] = await L(`__lit.game.g2s(350, 235)`);
    await driver.mouse('mousePressed', fx, fy, { button: 'left', clickCount: 1 });
    await driver.mouse('mouseReleased', fx, fy, { button: 'left', clickCount: 1 });
    await elapse(400, 'a frame lands the press');
    const r3 = await readout();
    ok('field press drops a packet', /^packet at x = 3\.1/.test(r3.note), r3.note);
    const f1 = await pathOf(2, 256);
    if (f0 && f1) {
        const mid = 235; // the field pane's centre line, F_Y + F_H / 2
        const far = (i) => Math.abs(f0[i][0] - 350) > 120;
        let sab = 0, sbb = 0;
        for (let i = 0; i < 256; i++) if (far(i)) { const a = f1[i][1] - mid, b = f0[i][1] - mid; sab += a * b; sbb += b * b; }
        const r = sab / sbb;
        let best = 0, at = 0, farMax = 0;
        for (let i = 0; i < 256; i++) {
            const e = Math.abs(f1[i][1] - mid - r * (f0[i][1] - mid));
            if (e > best) { best = e; at = f0[i][0]; }
            if (far(i)) farMax = Math.max(farMax, e);
        }
        ok('the field changes where the packet was dropped', Math.abs(at - 350) < 40 && best > 5 * farMax,
            `peak residual ${best.toFixed(2)} at x=${at.toFixed(0)}, far residual ${farMax.toFixed(2)}`);
    } else ok('field path drawn (256 points)', false);
    await driver.key(' ');
    await driver.waitFor(`!${PRIMS}.some(p => p.text === 'paused')`, { timeout: 5000, label: 'running again' });

    // 5. drag the dissipation slider to its low end: ν rises, k_ν drops
    const knu0 = r3.knu;
    const lbl = await L(`(() => { const p = ${PRIMS}.find(p => p.text && p.text.startsWith('dissipation')); return p ? [p.x, p.y] : null })()`);
    ok('dissipation label found', !!lbl);
    if (lbl) {
        // the slider sits under its label (larger y): its 4 px track is the
        // first one below the label; press there and drag right (ν up)
        const trackY = await L(`(() => { const t = ${PRIMS}.filter(p => p.kind === 'rect' && p.h === 4 && p.y > ${lbl[1]} && p.y < ${lbl[1]} + 60).sort((a, b) => a.y - b.y)[0]; return t ? t.y + 2 : ${lbl[1] + 25} })()`);
        const [ax, ay] = await L(`__lit.game.g2s(${lbl[0] + 20}, ${trackY})`);
        const [bx] = await L(`__lit.game.g2s(${lbl[0] + 290}, ${trackY})`);
        await driver.mouse('mousePressed', ax, ay, { button: 'left', clickCount: 1 });
        for (let i = 1; i <= 8; i++) {
            await driver.mouse('mouseMoved', ax + ((bx - ax) * i) / 8, ay, { button: 'left' });
            await elapse(40, 'the slider tracks the drag');
        }
        await driver.mouse('mouseReleased', bx, ay, { button: 'left', clickCount: 1 });
        await elapse(400, 'a frame lands the drag');
        const r4 = await readout();
        ok('dissipation slider moves k_ν down', r4.knu < knu0, `k_ν ${knu0} → ${r4.knu}`);
    }

    // 6. the l key flips λ (f is the host's fullscreen key)
    const lam0 = (await readout()).lam;
    await driver.key('l');
    await elapse(400, 'a frame lands the key');
    const lam1 = (await readout()).lam;
    ok('l flips λ', lam0 !== lam1 && /focusing/.test(lam1), `${lam0} → ${lam1}`);

    // 7. still stepping, still finite
    const r5 = await readout();
    await elapse(1500, 'more stepping');
    const r6 = await readout();
    ok('still advancing after the pokes', r6.t > r5.t, `t ${r5.t} → ${r6.t}`);
    ok('wave action finite', Number.isFinite(r6.N) && r6.N > 0 && r6.N < 100, String(r6.N));
    console.log(`  readout: t=${r6.t} N=${r6.N} k_ν=${r6.knu} slope=${r6.slope} ${r6.ms} ms/frame, ${r6.lam}`);

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(SHOT, Buffer.from(shot.data, 'base64'));
    console.log(`  shot: ${SHOT}`);

    const errs = (driver.consoleErrors ?? []).filter((e) => !NOISE.test(e));
    ok('no console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 600));
} finally {
    for (const r of results) console.log(r);
    await driver.close();
    own?.close();
}
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
// The driver's socket and the dev server's health loop can keep node
// alive after close(); the verdict is in, so leave.
process.exit(0);
