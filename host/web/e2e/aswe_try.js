// The Bush edition as a shipped bundle: the central page is a single clean
// copy of the essay, its editorial-map links open the trail pages with real
// clicks, and those pages' live widgets rewrite their env through real key
// input. This is intentionally a whole-page showcase, not a unit probe of the
// widget kit.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';

const { base, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,1000'] });
const ev = (e) => d.eval(e, true);
const showCard = async (id, dy = 80) => {
    await ev(`(() => { const c = __lit.cards.find((c) => c.id === ${JSON.stringify(id)}); if (c) __lit.centerOn(c.x + c.w / 2, c.y + ${dy}); })()`);
    await d.frames(3);
};
const centerQuery = async (expr) => {
    await ev(`(() => { const a = (${expr}); if (!a) return false; const r = a.getBoundingClientRect(); const cr = document.querySelector('canvas').getBoundingClientRect(); const [x, y] = __lit.s2p(r.left + r.width / 2 - cr.left, r.top + r.height / 2 - cr.top); __lit.centerOn(x, y); return true; })()`);
    await d.frames(3);
};
const waitClickable = (expr, label) =>
    d.waitFor(
        `(() => { const el = (${expr}); if (!el) return false; const r = el.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; if (!(r.width > 0 && r.height > 0) || x < 0 || y < 0 || x > innerWidth || y > innerHeight) return false; const top = document.elementFromPoint(x, y); return !!top && (top === el || el.contains(top)); })()`,
        { timeout: 10000, label },
    );
const cardId = (frag) => ev(`__lit.cards.find((c) => c.text.startsWith(${JSON.stringify(frag)}))?.id ?? ''`);
// A freshly opened page typesets its prose and root-flows the column
// for a while, moving the cards below each bake. Centering on a link
// before that settles can leave it off screen once the column moves,
// so wait until the card boxes hold still for half a second first.
const layoutSettled = async (label) => {
    let last = '', same = 0;
    for (let i = 0; i < 120; i++) {
        const snap = await ev(`JSON.stringify(__lit.doc.cards().map((c) => [Math.round(c.y), Math.round(c.h || 0)]))`);
        same = snap === last ? same + 1 : 0;
        last = snap;
        if (same >= 5) return;
        await d.frames(6);
    }
    throw new Error(`${label}: the page layout did not settle`);
};

try {
    // `?demo` is the app's quiet-boot flag: no library join, no welcome,
    // and no all-bundle mint. Mint exactly the nine-page Bush bundle through
    // the same publisher path the dev boot uses.
    const trailLeaves = ['memex-trails', 'storage-density', 'selection-speed', 'army-of-typewriters', 'speech-to-the-record', 'dry-photography', 'symbolic-logic-machines', 'new-encyclopedias'];
    const minted = ['reference/as-we-may-think', ...trailLeaves.map((leaf) => `reference/${leaf}`)];
    await d.boot(`${base}?demo`);
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ${JSON.stringify(minted)} })`, true, 180000);
    await d.openPage('reference/as-we-may-think', { timeout: 180000 });

    // 1. The shipped central artifact is the clean 31-card edition, not the
    // replay-duplicated draft that first landed here.
    await d.waitFor(`__lit.doc.cards().length === 31`, { timeout: 30000, label: 'essay cards mounted' });
    const stats = await ev(`(() => { const ts = __lit.doc.cards().map((c) => c.text); return {
        cards: ts.length,
        titles: ts.filter((t) => t.startsWith('= As We May Think')).length,
        duplicates: ts.length - new Set(ts).size,
        prose: __lit.doc.cards().filter((c) => c.kind === 'prose').length,
        status: __lit.status,
    }; })()`);
    check('main page has 31 prose cards once each', stats.cards === 31 && stats.prose === 31 && stats.titles === 1 && stats.duplicates === 0, JSON.stringify(stats));
    check('main page has no live error', !stats.status.includes('live:'), stats.status);
    const mapCard = await cardId('== The map this edition makes');
    check('editorial map card is present', !!mapCard);

    // 2. Every visible editorial-map link is a real anchor. Press each with
    // the hit-tested mouse path, then press the trail page's backlink the
    // same way. This catches bad bare-name resolution, missing bundle pages
    // and a baked overlay that would steal the click.
    await d.waitFor(`[...document.querySelectorAll('a.proselink')].some((a) => (a.getAttribute('href') ?? '').includes('storage-density'))`, { timeout: 30000, label: 'storage-density anchor baked' });
    const trailLinks = await ev(`(() => { const as = [...document.querySelectorAll('a.proselink')].map((a) => a.getAttribute('href') ?? ''); return Object.fromEntries(${JSON.stringify(trailLeaves)}.map((leaf) => [leaf, as.filter((h) => h.includes(leaf)).length])); })()`);
    check('all eight trail links bake as anchors', Object.values(trailLinks).every((n) => n > 0), JSON.stringify(trailLinks));

    for (const leaf of trailLeaves) {
        // Returning to the essay is asynchronous typography, not a static
        // DOM swap: the anchor exists before its overlay has been laid out.
        // Wait for a real box and let frames settle before measuring where
        // to press, just as a person would press the visible link.
        const trailSel = `[data-card-id="${mapCard}"] a.proselink[href*="${leaf}"]`;
        await d.waitForEl(trailSel, { timeout: 30000, visible: true });
        await d.frames(3);
        const trailLink = `document.querySelector(${JSON.stringify(trailSel)})`;
        await centerQuery(trailLink);
        await waitClickable(trailLink, `${leaf} link clickable`);
        await d.clickQuery(trailLink);
        await d.waitFor(`window.__lit?.doc?.name?.().endsWith('/${leaf}')`, { timeout: 30000, label: `${leaf} page open` });
        check(`main link opens ${leaf}`, true);

        if (leaf === 'storage-density') {
            // The page's real range control rewrites storage_gb. Press End
            // on the focused input; the dependent live code must rebake
            // without an error.
            const gb = await cardId('storage_gb\n');
            check('storage_gb widget is present', !!gb);
            await showCard(gb);
            await d.clickEl(`[data-card-id="${gb}"] input[type=range]`);
            await d.key('End');
            await d.waitFor(`__lit.liveEnv?.storage_gb === 2048`, { timeout: 10000, label: 'storage_gb = 2048' });
            await d.waitFor(`!__lit.status.includes('live:')`, { timeout: 10000, label: 'storage figure rebaked clean' });
            check('storage-density slider updates the live model', true);
        }

        if (leaf === 'selection-speed') {
            // Selection speed's query box and record-count slider are live
            // input. The query uses key selection and replacement; no
            // synthetic input events.
            const q = await cardId('q\n');
            const nrec = await cardId('nrec\n');
            check('selection widgets are present', !!q && !!nrec, `q=${q} nrec=${nrec}`);
            await showCard(q);
            await d.clickEl(`[data-card-id="${q}"] input[type=text]`);
            await d.key('Home');
            await d.key('End', { modifiers: 8 });
            await d.typeKeys('trail');
            await d.waitFor(`__lit.liveEnv?.q === 'trail'`, { timeout: 10000, label: 'query env = trail' });
            check('query text widget updates the live model', true);

            await showCard(nrec);
            await d.clickEl(`[data-card-id="${nrec}"] input[type=range]`);
            await d.key('End');
            await d.waitFor(`__lit.liveEnv?.nrec === 20000`, { timeout: 10000, label: 'nrec env = 20000' });
            await d.waitFor(`!__lit.status.includes('live:')`, { timeout: 10000, label: 'selection figure rebaked clean' });
            check('record-count slider updates the live selection figure', true);
        }

        await d.waitFor(`[...document.querySelectorAll('a.proselink')].some((a) => (a.getAttribute('href') ?? '').includes('as-we-may-think'))`, { timeout: 30000, label: `${leaf} backlink baked` });
        const backLink = `[...document.querySelectorAll('a.proselink')].find((a) => (a.getAttribute('href') ?? '').includes('as-we-may-think'))`;
        await layoutSettled(`${leaf} layout`);
        await centerQuery(backLink);
        await waitClickable(backLink, `${leaf} backlink clickable`);
        await d.clickQuery(backLink);
        await d.waitFor(`window.__lit?.doc?.name?.().endsWith('/as-we-may-think')`, { timeout: 30000, label: 'essay reopened' });
        await d.waitFor(`__lit.doc.cards().length === 31`, { timeout: 30000, label: 'essay cards remounted' });
        await d.frames(3);
        check(`${leaf} backlink opens the essay`, true);
    }

    for (const e of d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(String(e))))) {
        console.log('console.error:', e);
        check('no console errors', false, e);
    }
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'aswe ok' : 'ASWE FAILED');
process.exit(ok ? 0 : 1);
