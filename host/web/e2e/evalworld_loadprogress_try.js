// r[verify ui.load.progress]
// evalworld_loadprogress_try.js — open an eval-world page and prove the
// world build reports real stages while it runs. The press on Allow is a
// real hit-tested press; state reads through __lit only observe.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const { base, close: closeVite } = await serve();
const PAGE = process.env.EVALWORLD_PAGE ?? 'evalworld/eval-world';
const SHOTS = process.env.LIT_SHOTS ?? join(tmpdir(), 'evalworld-loadprogress');
mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let failed = 0;
const check = (name, ok, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : `. ${detail}`}`);
    if (!ok) failed++;
};

const probe = `(() => ({
    status: __lit?.status ?? '',
    page: __lit?.doc?.name?.() ?? '',
    gameOn: __lit?.game?.on?.() ?? false,
    frames: __lit?.game?.frames?.() ?? 0,
    load: __lit?.gameLoad ?? null,
    panel: !!document.querySelector('.loadpanel'),
    cap: !!document.querySelector('.readask'),
    hostAsk: !!document.querySelector('.hostaskgo'),
    run: !!document.querySelector('.cardplay'),
}))()`;

const d = await Driver.launch({ headless: true });
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 850, deviceScaleFactor: 1, mobile: false });
    const boot0 = Date.now();
    await d.boot(`${base}?demo`, { timeout: 180000 });
    // Mint only the page under test. The whole dev bundle mint is a
    // publisher task and can dwarf the opening cost this probe measures.
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: [${JSON.stringify(PAGE)}] })`, true, 120000);
    const bootMs = Date.now() - boot0;
    const t0 = Date.now();
    await d.eval(`__lit.openPage(${JSON.stringify(PAGE)}); 'open'`, true);

    const seen = new Map();
    let panelSeen = false;
    let moduleProgress = false;
    let indeterminateActive = false;
    let allowed = false;
    let runPressed = false;
    let final = null;
    let panelShot = false;
    const shot = async (name) => {
        const png = await d.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(join(SHOTS, name), Buffer.from(png.data, 'base64'));
    };
    for (let i = 0; i < 1000 && Date.now() - t0 < 180000; i++) {
        const s = await d.eval(probe, true, 10000).catch(() => null);
        if (s?.load?.stages) {
            for (const st of s.load.stages) {
                const old = seen.get(st.id) ?? { states: new Set(), details: new Set(), ms: 0 };
                old.states.add(st.state);
                if (st.detail) old.details.add(st.detail);
                if (st.ms) old.ms = Math.max(old.ms, st.ms);
                seen.set(st.id, old);
            }
            panelSeen ||= s.panel;
            if (s.panel && !panelShot) {
                panelShot = true;
                await shot('panel.png').catch(() => {});
            }
            const mod = s.load.stages.find((x) => x.id === 'module');
            moduleProgress ||= !!(mod && mod.state === 'active' && (mod.progress !== null || /\/.*s|ready|B/.test(mod.liveDetail ?? mod.detail ?? '')));
            indeterminateActive ||= s.load.stages.some((x) => x.state === 'active' && x.id !== 'module');
        }
        if (s?.run && !runPressed && /wants host powers/.test(s.status)) {
            await d.clickQuery(`document.querySelector('.cardplay')`);
            runPressed = true;
        }
        if ((s?.cap || s?.hostAsk) && !allowed) {
            const sel = s.hostAsk
                ? `document.querySelector('.hostaskgo')`
                : `[...document.querySelectorAll('.readask button')].find((b) => b.textContent.trim() === 'Allow')`;
            await d.clickQuery(sel);
            allowed = true;
        }
        if (s?.gameOn && s.frames > 2) {
            final = s;
            break;
        }
        await sleep(120);
    }

    const ids = [...seen.keys()];
    check('world opens and draws frames', !!final, final ? '' : 'no running frames after 180 s');
    check('progress panel appeared', panelSeen);
    for (const id of ['module', 'assemble', 'check', 'compile', 'display', 'firstframe'])
        check(
            `stage ${id} ran`,
            !!(seen.get(id)?.states.has('active') || seen.get(id)?.states.has('done')),
            `saw ${[...(seen.get(id)?.states ?? [])].join(', ') || 'nothing'}`,
        );
    check('module stage carries byte extent or a ready state', moduleProgress || seen.get('module')?.states.has('done'));
    check('unmeasurable work is explicit activity', indeterminateActive);
    check('progress closes when the world runs', !!final && !final.load?.active);
    await shot('end.png').catch(() => {});
    console.log(`evalworld ${PAGE} boot+mint: ${bootMs} ms`);
    console.log(`evalworld ${PAGE} open-to-frames: ${Date.now() - t0} ms`);
    console.log(`stage ms: ${[...seen].map(([id, x]) => `${id}=${Math.round(x.ms)}`).join(' ')}`);
    console.log(`shots: ${SHOTS}`);

    await d.openPage('loadprogress-compile-error');
    await d.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'use game;\\nlet wrong: int = "wrong";'); __lit.syncCards()`);
    await d.eval('__lit.game.start()', true);
    await d.waitFor('/^compile failed:/.test(__lit.gameLoad.error)', { label: 'world compile failure' });
    const before = await d.eval('__lit.gameLoad');
    await sleep(800);
    const after = await d.eval('__lit.gameLoad');
    const compile = after.stages.find((s) => s.id === 'compile');
    check('a failed compile keeps its error visible and stops the opening clock',
        after.active && before.error === after.error && before.elapsed === after.elapsed);
    check('a failed compile reports how long its stage ran',
        compile?.state === 'error' && Number.isFinite(compile.ms) && compile.ms >= 0);
} finally {
    await d.close().catch(() => {});
    closeVite();
}
process.exit(failed ? 1 : 0);
