// FLAT TRACK stage 1+2: the Winter Throwdown page mints with the race
// tape as document-carried media, six drawn comic panels, page-scope
// comic print, and working panel-to-replay deep links. Real browser,
// real click on a panel surface, visual screenshots as the evidence.
// The tape-clock sync checks prove `host::media` end to end: the tape's
// playback head reaches the running game as input-shaped state, the
// replay snaps to a scrub, follows a playing tape, and holds on pause.
// r[verify game.media.frame]
//
//   node e2e/flattrack_try.js [--shots <dir>]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';

const shotsAt = process.argv.indexOf('--shots');
const SHOTS = shotsAt > 0 ? process.argv[shotsAt + 1] : null;
const { mkdirSync, writeFileSync } = await import('node:fs');
const { base, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1680,1050'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
async function shot(name) {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    const r = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${SHOTS}/${name}`, Buffer.from(r.data, 'base64'));
}

try {
    await d.boot(`${base}?demo`);
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ['reference/flattrack'] })`, true, 180000);
    await d.openPage('reference/flattrack', { timeout: 180000 });
    await d.waitFor(`__lit.doc.cards().some((c) => c.kind === 'video') && __lit.doc.cards().filter((c) => c.kind === 'panelhot').length === 6`, {
        timeout: 60000,
        label: 'video card and six panel surfaces',
    });
    await d.waitFor(`Object.keys(__lit.proseBmp).length >= 8`, { timeout: 90000, label: 'comic lettering typeset' });

    const stats = await ev(`(() => {
        const cs = __lit.doc.cards();
        const video = cs.find((c) => c.kind === 'video');
        return {
            cards: cs.length,
            panels: __lit.doc.page.metaKeys().filter((k) => k.startsWith('panel:')).length,
            strokes: __lit.doc.strokes().length,
            comics: cs.filter((c) => ['speech','thought','caption','shout'].includes(c.kind)).length,
            hot: cs.filter((c) => c.kind === 'panelhot').length,
            video: video?.text?.split('\\n')[1] ?? '',
            vidId: video?.id ?? '',
            stream: video?.text?.includes('\\nparts blob:') ?? false,
            docmedia: (() => {
                const m = /^video video\\/mp4 stream:([0-9a-f]{64})$/m.exec(video?.text?.split('\\n')[1] ?? '');
                if (!m) return null;
                const mb = __lit.doc.page.blob('blob:' + m[1]);
                if (!mb) return null;
                const man = JSON.parse(new TextDecoder().decode(mb));
                const lens = man.parts.map((h) => __lit.doc.page.blob('blob:' + h)?.byteLength ?? 0);
                return { size: man.size, parts: man.parts.length, held: lens.filter((n) => n > 0).length, bytes: lens.reduce((a, b) => a + b, 0) };
            })(),
            addon: __lit.doc.page.metaGet('addons') ?? '',
            compile: __lit.compileError ?? null,
        };
    })()`);
    check('six drawn panels, lettering, ink, and click surfaces exist', stats.panels === 6 && stats.comics === 12 && stats.hot === 6 && stats.strokes > 100, JSON.stringify(stats));
    check('the race tape is document media, not a URL embed', /^video video\/mp4 (blob:|stream:)/.test(stats.video) && stats.stream, stats.video);
    check('every stream part is really in the document blob map', !!stats.docmedia && stats.docmedia.size > 10_000_000 && stats.docmedia.held === stats.docmedia.parts && stats.docmedia.bytes === stats.docmedia.size, JSON.stringify(stats.docmedia));
    check('page-scope comic print activation is document data', stats.addon.includes('nina.comic'), stats.addon);
    check('the replay program compiles', !stats.compile, String(stats.compile));

    const vsel = `[data-card-id="${stats.vidId}"] video`;
    await d.waitFor(`(() => { const v = document.querySelector('${vsel}'); return v && v.readyState >= 1 && v.duration > 100; })()`, {
        timeout: 30000,
        label: 'document-streamed race tape metadata',
    });
    const vstat = await ev(`(async () => {
        const v = document.querySelector('${vsel}');
        if (!v) return { error: 'missing video element' };
        v.currentTime = 70;
        const outcome = await new Promise((res) => {
            const timer = setTimeout(() => res('timeout'), 8000);
            v.addEventListener('seeked', () => { clearTimeout(timer); res('seeked'); }, { once: true });
        });
        return { outcome, duration: v.duration, time: v.currentTime, ready: v.readyState, src: v.src.slice(0, 100) };
    })()`);
    check('the embedded tape loads through the media worker and seeks to 1:10', vstat.outcome === 'seeked' && Math.abs(vstat.time - 70) < 0.5, JSON.stringify(vstat));

    await ev(`__lit.setView(0, 0, 0.46); __lit.centerOn(820, 850); 1`);
    await d.frames(5);
    await shot('flattrack-comic.png');

    // Start the replay, then click a panel's visible chip surface through
    // real input. The click handler writes ordinary replicated card props;
    // the running game consumes them as its seek.
    await ev(`__lit.compileError ?? ""`).then((err) => check('no compile error before run', !err, err));
    await ev(`__lit.game.start()`);
    await d.waitFor(`__lit.game.frames() > 8`, { timeout: 30000, label: 'flattrack replay running' });
    check('the race replay runs', true);
    await shot('flattrack-replay.png');

    const target = await ev(`__lit.doc.cards().filter((c) => c.kind === 'panelhot')[3]?.id`);
    check('found the boot-panel click surface', !!target, String(target));
    await ev(`(() => { const c = __lit.doc.cards().find((x) => x.id === '${target}'); __lit.setView(0, 0, 0.62); __lit.centerOn(c.x + c.w/2, c.y + c.h/2); return true; })()`);
    await d.frames(4);
    await d.clickQuery(`document.querySelector('[data-card-id="${target}"]')`);
    // seek itself is consumed by the running game within a tick, so the
    // stable evidence of the click dispatch is the note it leaves behind.
    await d.waitFor(`/1:10/.test(__lit.doc.cards().find((c) => c.props?.name === 'racecontrol')?.props?.note ?? '')`, {
        timeout: 10000,
        label: 'panel click wrote the racecontrol deep link',
    });
    const note = await ev(`__lit.doc.cards().find((c) => c.props?.name === 'racecontrol')?.props?.note ?? ''`);
    check('panel deep-link wrote second 70 and its label', /1:10/.test(note), note);
    await d.waitFor(`(__lit.game.rep()?.prims ?? []).some((p) => String(p.text ?? '').startsWith('video 1:1'))`, {
        timeout: 10000,
        label: 'running replay jumped to the panel second',
    });
    check('the running replay consumed the deep link', true);
    await d.frames(10);
    await shot('flattrack-deeplink.png');

    // The tape's element exists while its card is in view — bring it
    // back on screen before the sync checks (the feed is honestly
    // on-screen state: no element, no clock).
    await ev(`(() => { const c = __lit.doc.cards().find((x) => x.id === '${stats.vidId}'); __lit.setView(0, 0, 0.62); __lit.centerOn(c.x + c.w/2, c.y + c.h/2); return true; })()`);
    await d.waitFor(`!!document.querySelector('${vsel}')`, { timeout: 10000, label: 'tape element back in view' });
    await d.frames(4);

    // Tape-clock sync. The tape is paused at 1:10 from the seek check
    // while the replay free-runs — first scrub it elsewhere and watch
    // the replay snap and hold, then play it and watch the replay
    // follow, then pause and watch both hold together. HUD reads are
    // atomic with the tape read in one eval so nothing races; the
    // floored second display gets ±1s of slack.
    const hudAt = `(function () {
        const p = (__lit.game.rep()?.prims ?? []).map((x) => String(x.text ?? '')).find((t) => t.startsWith('video '));
        const m = /video (\\d):(\\d\\d)/.exec(p ?? '');
        return m ? parseInt(m[1]) * 60 + parseInt(m[2]) : -1;
    })()`;
    const scrub = await ev(`(async () => {
        const v = document.querySelector('${vsel}');
        v.currentTime = 45;
        await new Promise((res) => {
            const timer = setTimeout(() => res('timeout'), 8000);
            v.addEventListener('seeked', () => { clearTimeout(timer); res('seeked'); }, { once: true });
        });
        return 'done';
    })()`);
    await d.waitFor(`(${hudAt}) >= 44 && (${hudAt}) <= 46`, { timeout: 10000, label: 'replay snapped to the scrubbed tape head' });
    const held1 = await ev(`(${hudAt})`);
    await new Promise((r) => setTimeout(r, 1400));
    const held2 = await ev(`(${hudAt})`);
    check('a scrub of the paused tape snaps the replay and holds it', held1 === held2 && held1 >= 44 && held1 <= 46, `${held1} → ${held2}`);

    const follow = await ev(`(async () => {
        const v = document.querySelector('${vsel}');
        v.muted = true;
        await v.play();
        await new Promise((r) => setTimeout(r, 2600));
        return { tape: Math.floor(v.currentTime), hud: (${hudAt}), playing: !v.paused };
    })()`);
    check('a playing tape drives the replay clock', follow.playing && Math.abs(follow.tape - follow.hud) <= 1, JSON.stringify(follow));

    const hold = await ev(`(async () => {
        const v = document.querySelector('${vsel}');
        v.pause();
        await new Promise((r) => setTimeout(r, 200));
        const a = { tape: Math.floor(v.currentTime), hud: (${hudAt}) };
        await new Promise((r) => setTimeout(r, 1300));
        const b = { tape: Math.floor(v.currentTime), hud: (${hudAt}) };
        return { a, b };
    })()`);
    check('pausing the tape pauses the replay with it', hold.a.hud === hold.b.hud && Math.abs(hold.b.tape - hold.b.hud) <= 1, JSON.stringify(hold));

    // The cross-window bus end to end: a kind:'media' presence packet
    // is what another window's scan broadcasts (mediasync.ts), so
    // injecting one exercises recv → adoption → tape element → feed →
    // the game's clock, everything but the BroadcastChannel hop
    // itself. The tape sits paused near 56 here; a fresh packet
    // playing at 80 must move it, a stale one must not.
    // r[verify game.media.frame]
    const remote = await ev(`(async () => {
        const ch = new BroadcastChannel('lit-presence');
        ch.postMessage({ kind: 'media', id: 'e2e-remote-window', mcard: 'racetape', mt: 80, mdur: 108, mplay: true, mat: Date.now() });
        ch.close();
        await new Promise((r) => setTimeout(r, 2500));
        const v = document.querySelector('${vsel}');
        return { t: v.currentTime, playing: !v.paused, hud: (${hudAt}) };
    })()`);
    check('a remote window\'s transport adopts into the tape and drives the replay', remote.playing && remote.t > 79 && Math.abs(Math.floor(remote.t) - remote.hud) <= 1, JSON.stringify(remote));

    const before = remote.t;
    const stale = await ev(`(async () => {
        const ch = new BroadcastChannel('lit-presence');
        ch.postMessage({ kind: 'media', id: 'e2e-remote-window', mcard: 'racetape', mt: 5, mdur: 108, mplay: false, mat: Date.now() - 600000 });
        ch.close();
        await new Promise((r) => setTimeout(r, 1200));
        const v = document.querySelector('${vsel}');
        return { t: v.currentTime };
    })()`);
    check('a stale transport is out-freshed and ignored', stale.t > before && stale.t < 90, JSON.stringify({ before, after: stale.t }));
    await shot('flattrack-sync.png');

    // The tear-off wiring: an ⌥T keydown opens a window whose URL is
    // the current view — page, camera and game flag all ride the
    // hash. window.open is stubbed for the capture. The key is real
    // CDP input (modifier 1 is Alt), so it goes through focus like a
    // person's key. The handler reads e.code, so the event names it.
    await ev(`(() => {
        window.__tearOpened = [];
        window.__tearOrig = window.open;
        window.open = (u) => { window.__tearOpened.push(String(u)); return null; };
    })()`);
    const altT = { key: 't', code: 'KeyT', windowsVirtualKeyCode: 84, modifiers: 1 };
    await d.send('Input.dispatchKeyEvent', { type: 'keyDown', ...altT });
    await d.send('Input.dispatchKeyEvent', { type: 'keyUp', ...altT });
    const tear = await ev(`(() => {
        window.open = window.__tearOrig;
        const opened = window.__tearOpened;
        delete window.__tearOrig;
        delete window.__tearOpened;
        return { opened, hash: location.hash.slice(0, 60) };
    })()`);
    check('⌥T tears the view off into a window at the same camera', tear.opened.length === 1 && tear.opened[0].includes('@') && tear.opened[0].includes('flattrack'), JSON.stringify(tear).slice(0, 160));

    for (const e of d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(String(e))))) {
        console.log('console.error:', e);
        check('no console errors', false, e);
    }
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'flattrack ok' : 'FLATTRACK FAILED');
process.exit(ok ? 0 : 1);
