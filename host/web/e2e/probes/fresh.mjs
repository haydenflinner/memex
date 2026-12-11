/**
 * First-visit smoke: every entry link a newcomer might open, each in a
 * brand-new Chrome profile (empty IndexedDB, no room secrets), at desktop
 * and phone size. Fails on what a fresh user actually trips over:
 *
 *   - boot never mounts, or mounts past the budget
 *   - uncaught exceptions / console errors / same-origin HTTP errors
 *   - a bundled tape game that doesn't compile (`bakeTape: … doesn't compile`)
 *   - deprecated wasm init calls
 *   - a room visitor flagged "your version" without touching anything
 *   - the placeholder lobby shown uncovered while the room is joining
 *   - the canvas engine trapped (`__lit.engineCrashed`)
 *   - a `#/name` link that lands somewhere else
 *
 * Runs against production by default, or a local build via LIT_BASE:
 *
 *   node e2e/fresh.js                         # https://nina.family/
 *   LIT_BASE=http://localhost:5173/ node e2e/fresh.js
 *   FRESH_ONLY=room node e2e/fresh.js         # substring filter on case names
 *
 * Software WebGPU (swiftshader, the Linux default here) has its own
 * darkly failures, `createBuffer … too large`, readback map errors.
 * Those are reported as `soft` and don't fail the run unless
 * FRESH_STRICT_GPU=1 (use that on a machine with a real GPU).
 */
import { mkdirSync } from 'node:fs';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from '../drive.js';

const BASE = (process.env.LIT_BASE ?? 'https://nina.family/').replace(/\/?$/, '/');
const BUDGET_MS = Number(process.env.FRESH_BUDGET_MS ?? 20000);
const SETTLE_MS = Number(process.env.FRESH_SETTLE_MS ?? 12000);
const ONLY = process.env.FRESH_ONLY ?? '';
const SHOTS = process.env.FRESH_SHOTS ?? '';
const STRICT_GPU = process.env.FRESH_STRICT_GPU === '1';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const DESKTOP = { w: 1600, h: 1000, mobile: false };
const PHONE = { w: 390, h: 844, mobile: true };
// `room`: production `/` boots into the default room (room.json); a local
// vite has none, so the case just checks a clean home boot there.
const CASES = [
    { name: 'root', path: '', vp: DESKTOP, room: true },
    { name: 'root-phone', path: '', vp: PHONE, room: true },
    { name: 'home', path: '?home', vp: DESKTOP, page: 'welcome' },
    { name: 'home-phone', path: '?home', vp: PHONE, page: 'welcome' },
    // Bare names at home never reach the wire (your `help` is yours),
    // deep links to library pages carry the qualified `user/page` form.
    // These also exercise the pending-retry: the ambient catalog often
    // lands *after* the boot applyHash has already classified.
    { name: 'home-pong', path: '?home#/nina.family/pong', vp: DESKTOP, page: 'pong', settle: 45000 },
    { name: 'home-help', path: '?home#/nina.family/help', vp: DESKTOP, page: 'help', settle: 45000 },
].filter((c) => c.name.includes(ONLY));

// darkly under swiftshader. Environment, not app (see header).
const SOFT_GPU = [
    /createBuffer failed/,
    /readback buffer mapping failed/,
    /\[engine\] (request failed|darkly trapped)/,
    /RuntimeError: unreachable/,
    /panicked at .*wgpu/,
];
// Remote relays/DNS a sandbox may not reach, and the optional local
// `literate --serve` ink-reader probe (:7347), not first-visit bugs.
const NET_NOISE = [/iroh\.link/, /relay\./, /127\.0\.0\.1:7347/];

let passed = 0;
let failed = 0;
let soft = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

async function runCase(c) {
    console.log(`\n# ${c.name}  ${BASE}${c.path}  (${c.vp.w}×${c.vp.h})`);
    const linux = process.platform === 'linux';
    const driver = await Driver.launch({
        args: [
            `--window-size=${c.vp.w},${c.vp.h + 200}`,
            '--enable-unsafe-webgpu',
            ...(linux ? ['--use-webgpu-adapter=swiftshader', '--enable-unsafe-swiftshader'] : []),
        ],
    });
    const warnings = [];
    const httpErr = [];
    const origin = new URL(BASE).origin;
    const base = driver.ws.onmessage;
    driver.ws.onmessage = (ev) => {
        base(ev);
        const m = JSON.parse(ev.data);
        if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'warning')
            warnings.push(m.params.args?.map((a) => a.value ?? a.description).join(' ') ?? '');
        if (m.method === 'Network.responseReceived' && m.params.response.status >= 400) {
            const u = m.params.response.url;
            if (u.startsWith(origin)) httpErr.push(`${m.params.response.status} ${u}`);
        }
    };
    try {
        await driver.send('Network.enable');
        await driver.send('Emulation.setDeviceMetricsOverride', {
            width: c.vp.w,
            height: c.vp.h,
            deviceScaleFactor: c.vp.mobile ? 3 : 1,
            mobile: c.vp.mobile,
        });
        const t0 = Date.now();
        await driver.navigate(BASE + c.path);
        let mountedAt = 0;
        while (Date.now() - t0 < BUDGET_MS * 2) {
            const m = await driver
                .eval(`(window.__litBoot ?? []).some((x) => x[0] === 'mounted')`)
                .catch(() => false);
            if (m) {
                mountedAt = Date.now() - t0;
                break;
            }
            await sleep(200);
        }
        check('boot mounts', mountedAt > 0, `no 'mounted' mark in ${BUDGET_MS * 2}ms`);
        if (mountedAt) check(`mounted within ${BUDGET_MS}ms`, mountedAt <= BUDGET_MS, `${mountedAt}ms`);

        // Settle: sample what the newcomer actually sees each beat.
        const samples = [];
        const end = Date.now() + (c.settle ?? SETTLE_MS);
        while (Date.now() < end) {
            const s = await driver
                .eval(`(() => {
                    const l = window.__lit, r = l?.room?.();
                    return {
                        id: l?.doc?.id ?? '', name: l?.doc?.name?.() ?? '',
                        veil: !!document.querySelector('.bootveil'),
                        mode: r?.mode ?? '', connected: !!r?.connected,
                        forked: !!r?.forked, crashed: !!l?.engineCrashed,
                    };
                })()`)
                .catch(() => null);
            if (s) samples.push(s);
            await sleep(250);
        }
        const last = samples.at(-1) ?? {};
        console.log(`       landed on "${last.name}" (${last.id})${last.mode ? ` · room ${last.mode}${last.connected ? ' connected' : ''}` : ''}`);
        const inRoom = c.room && last.mode === 'viewer';
        if (inRoom) {
            const pre = samples.filter((s) => s.id && !s.id.startsWith('library-') && !s.veil);
            check('room: no uncovered placeholder page while joining', !pre.length, `${pre.length} samples on "${pre[0]?.name}"`);
            check('room: not "your version" before any edit', !samples.some((s) => s.forked));
            check('room: lands on a host page', last.id.startsWith('library-'), last.id);
        } else if (c.page) {
            check(`lands on #/${c.page}`, last.name === c.page, `got "${last.name}"`);
        }

        const crashed = samples.some((s) => s.crashed);
        const errs = driver.consoleErrors.filter((e) => !NET_NOISE.some((r) => r.test(e)));
        const gpu = errs.filter((e) => SOFT_GPU.some((r) => r.test(e)));
        const hard = errs.filter((e) => !SOFT_GPU.some((r) => r.test(e)));
        if (STRICT_GPU || !linux) {
            check('canvas engine alive', !crashed);
            check('no GPU/engine errors', !gpu.length, gpu[0]?.slice(0, 160));
        } else if (crashed || gpu.length) {
            soft++;
            console.log(`  soft engine ${crashed ? 'trapped' : 'errors'} under swiftshader (${gpu.length}) — ${gpu[0]?.slice(0, 120)}`);
        }
        check('no console errors', !hard.length, hard.slice(0, 3).map((e) => e.slice(0, 200)).join(' | '));
        check('no same-origin HTTP errors', !httpErr.length, httpErr.slice(0, 3).join(', '));
        const tape = warnings.filter((w) => /^bakeTape:/.test(w));
        check('bundled tapes compile', !tape.length, tape[0]?.slice(0, 200));
        const dep = warnings.filter((w) => /deprecated parameters for the initialization function/.test(w));
        check('no deprecated wasm init', !dep.length, `${dep.length}×`);

        if (SHOTS) {
            mkdirSync(SHOTS, { recursive: true });
            const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
            writeFileSync(join(SHOTS, `${c.name}.png`), Buffer.from(shot.data, 'base64'));
        }
    } finally {
        await driver.close();
    }
}

for (const c of CASES) {
    try {
        await runCase(c);
    } catch (e) {
        check(`${c.name} ran`, false, String(e?.message ?? e).slice(0, 200));
    }
}
console.log(`\n${passed} passed, ${failed} failed${soft ? `, ${soft} soft-GPU` : ''}`);
process.exit(failed ? 1 : 0);
