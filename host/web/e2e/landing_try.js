// The one-click front door (landing.ts, Landing.svelte): a bare first
// visit meets one question over the booting app, at phone and desktop
// size. One click on any goal stores the choice with silent device
// detection, closes the overlay and opens Step 1 of that journey.
// `#start` and the menu's "pages for you" show the stored trail of real
// links; "open all" opens each link in a tab; "pick another path"
// returns to the one-screen picker.
//
//   LIT_BASE=http://127.0.0.1:5199/ node e2e/landing_try.js
//   SHOTS=/some/dir node e2e/landing_try.js   # keep screenshots
//
// r[verify app.landing.when] r[verify app.landing.quiz] r[verify app.landing.questions]
// r[verify app.landing.result] r[verify app.landing.open-all] r[verify app.landing.return]
// r[verify app.landing.again] r[verify app.landing.fast]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync, mkdirSync } from 'node:fs';

const { base, close } = await serve();
const SHOTS = process.env.SHOTS ?? process.env.LIT_SHOTS ?? null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};
const shot = async (d, name) => {
    if (!SHOTS) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' }).catch((e) => console.log(`  (no ${name}.png: ${e.message})`));
    if (s) writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(s.data, 'base64'));
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const result = (d) =>
    d.eval(`(() => ({
        head: document.querySelector('.landing h1')?.textContent ?? '',
        links: [...document.querySelectorAll('.landing .picks a')].map((a) => ({ tag: a.tagName, href: a.getAttribute('href'), page: a.dataset.page, laptop: !!a.querySelector('.tag') })),
        first: document.querySelector('.landing [data-act=first]')?.getAttribute('href') ?? null,
        all: document.querySelector('.landing [data-act=all]')?.textContent ?? '',
    }))()`);
const expected = (d, a) =>
    d.eval(
        `(async () => { await new Promise((r) => { const t = setInterval(() => window.__lit && (clearInterval(t), r()), 100); }); const m = await __lit.mod('landing'); const r = m.resultOf(${JSON.stringify(a)}); return { persona: r.persona.name, names: r.picks.map((p) => p.name) }; })()`,
        true,
    );

async function phone() {
    console.log('phone, 390 × 844, touch, a first visit');
    const d = await Driver.launch({ reader: true, landing: true });
    try {
        await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
        await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
        await d.navigate(`${base}?mode=pages`);
        await d.waitFor(`!!document.querySelector('.landing h1')`, { timeout: 60000, label: 'the front door' });
        const early = await d.eval(`!window.__lit`);
        console.log(`  (the front door showed ${early ? 'before' : 'after'} the app booted)`);
        await shot(d, 'phone-front-door');
        check('a bare first visit opens the one-screen front door', (await d.eval(`document.querySelector('.landing h1').textContent`)) === 'What do you want to try first?');
        check('the app underneath is inert', await d.eval(`document.getElementById('app').inert === true`));
        const small = await d.eval(
            `[...document.querySelectorAll('.landing button, .landing a')].filter((b) => { const r = b.getBoundingClientRect(); return r.width < 44 || r.height < 44; }).map((b) => b.textContent.trim())`,
        );
        check('every front-door target is at least 44 px', small.length === 0, JSON.stringify(small));
        check('a skip link is offered', await d.eval(`/Skip/.test(document.querySelector('.landing .skip')?.textContent ?? '')`));
        check('the page does not scroll sideways', await d.eval(`document.querySelector('.landing').scrollWidth <= innerWidth`));
        const firstHref = await d.eval(`document.querySelector('.landing [data-answer=gamemaker]')?.getAttribute('href')`);
        check('each choice is a real link to Step 1', firstHref === '#/journeys/gamedev-1', String(firstHref));

        // One click opens Step 1 directly (no follow-up questions)
        await d.waitForApp();
        await d.clickEl('.landing [data-answer=gamemaker]');
        await d.waitForPage('journeys/gamedev-1', { timeout: 90000 });
        check('one click opens journeys/gamedev-1 directly', true);
        check('the front door closed and app is live', await d.eval(`!document.querySelector('.landing') && !document.getElementById('app').inert`));
        const stored = await d.eval(`JSON.parse(localStorage.getItem('nina:landing'))`);
        check('the choice and silent phone detection are stored', stored?.draw === 'gamemaker' && stored?.device === 'phone' && stored?.opened === true, JSON.stringify(stored));

        // `#start` brings up the stored trail with phone reordering
        await d.navigate(`${base}#start`);
        await d.waitFor(`!!document.querySelector('.landing .picks')`, { timeout: 60000, label: 'the stored trail' });
        await shot(d, 'phone-trail');
        const r = await result(d);
        const want = await expected(d, { draw: 'gamemaker', device: 'phone' });
        check('the trail names the chosen path', r.head === `Path: ${want.persona}.`, r.head);
        check('the trail matches the phone-ordered picks', JSON.stringify(r.links.map((l) => l.page)) === JSON.stringify(want.names), JSON.stringify(r.links));
        check('laptop-only picks move to the end and are marked on phone', r.links.at(-1)?.laptop === true && r.links[0]?.laptop === false, JSON.stringify(r.links));
        check('every pick is a real <a href="#/page">', r.links.every((l) => l.tag === 'A' && l.href === `#/${l.page}`), JSON.stringify(r.links));
        check('"start with the first" links the first page', r.first === `#/${want.names[0]}`, r.first);

        // open all: one window.open per pick, at the pick's URL
        await d.eval(`window.__opened = []; window.open = (u, t) => { __opened.push([String(u), t]); return {}; }`);
        await d.clickEl('.landing [data-act=all]');
        const opened = await d.eval(`__opened`);
        check(
            'open all opens each page in a new tab',
            opened.length === want.names.length && opened.every(([u, t], i) => t === '_blank' && u === `${base}#/${want.names[i]}`),
            JSON.stringify(opened),
        );
        // a browser that blocks pop-ups gets told, not ignored
        await d.eval(`window.open = () => null`);
        await d.clickEl('.landing [data-act=all]');
        await sleep(100);
        check('blocked tabs are reported', new RegExp(`opened 0 of ${want.names.length}`).test(await d.eval(`document.querySelector('.landing .blocked')?.textContent ?? ''`)));

        // pick another path starts over and forgets the stored choice
        await d.clickEl('.landing [data-act=retake]');
        await sleep(200);
        check('pick another path returns to the one-screen picker', (await d.eval(`document.querySelector('.landing h1').textContent`)) === 'What do you want to try first?');
        check('pick another path forgets the stored choice', (await d.eval(`localStorage.getItem('nina:landing')`)) === null);
    } finally {
        await d.close?.();
    }
}

async function desktop() {
    console.log('desktop, 1280 × 800, a first visit');
    const d = await Driver.launch({ reader: true, landing: true });
    try {
        await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
        await d.navigate(base);
        await d.waitFor(`!!document.querySelector('.landing h1')`, { timeout: 60000, label: 'the front door' });
        await shot(d, 'desktop-front-door');
        await d.waitForApp();
        await d.clickEl('.landing [data-answer=artist]');
        await d.waitForPage('journeys/artist-1', { timeout: 90000 });
        await sleep(800);
        await shot(d, 'desktop-artist-step1');
        check('one click opens journeys/artist-1', true);
        const stored = await d.eval(`JSON.parse(localStorage.getItem('nina:landing'))`);
        check('desktop is detected silently and open is remembered', stored?.draw === 'artist' && stored?.device === 'laptop' && stored?.opened === true, JSON.stringify(stored));

        // a return visit after opening lands on the page, not the front door
        await sleep(1200);
        await d.navigate(base);
        await d.waitForApp();
        await sleep(2000);
        check('a return visit after reading skips the front door', await d.eval(`!document.querySelector('.landing')`));
        const at = await d.eval(`__lit.doc?.name?.()`);
        check('… and lands on the page the reader was reading', at === 'journeys/artist-1' || at?.endsWith('/journeys/artist-1'), String(at));

        // the menu's "pages for you" brings the stored trail back
        await d.eval(`dispatchEvent(new Event('nina:landing'))`);
        await d.waitFor(`!!document.querySelector('.landing .picks')`, { timeout: 5000, label: 'the trail again' });
        await shot(d, 'desktop-trail');
        const r = await result(d);
        check('"pages for you" shows the stored trail', r.head === 'Path: drawing and sharing art.', r.head);
        check('no "best on a laptop" tags on a laptop', r.links.every((l) => !l.laptop));
        await d.clickEl('.landing .foot.more button.link:last-of-type');
        await sleep(200);
        check('Close puts the trail away', await d.eval(`!document.querySelector('.landing')`));
    } finally {
        await d.close?.();
    }
}

async function skip() {
    console.log('skip, desktop');
    const d = await Driver.launch({ reader: true, landing: true });
    try {
        await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
        await d.navigate(base);
        await d.waitFor(`!!document.querySelector('.landing .skip')`, { timeout: 60000, label: 'the front door' });
        await d.clickEl('.landing .skip');
        await sleep(200);
        check('skip closes the front door', await d.eval(`!document.querySelector('.landing')`));
        await d.waitForApp();
        await d.navigate(base);
        await d.waitForApp();
        await sleep(1000);
        check('a skipped front door stays away on the next visit', await d.eval(`!document.querySelector('.landing')`));
    } finally {
        await d.close?.();
    }
    const d2 = await Driver.launch({ reader: true, landing: true });
    try {
        await d2.navigate(`${base}#/welcome`);
        await d2.waitForApp();
        await sleep(1000);
        check('a deep link on a first visit skips the front door', await d2.eval(`!document.querySelector('.landing')`));
    } finally {
        await d2.close?.();
    }
}

try {
    await phone();
    await desktop();
    await skip();
} finally {
    await close?.();
}
console.log(ok ? 'landing: all ok' : 'landing: FAILURES');
process.exit(ok ? 0 : 1);
