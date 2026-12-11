/**
 * Map-idiom navigation e2e. Real CDP pointer input only: a hover-hold
 * blooms the next layer, a short uncertain drag cancels, and a
 * hold-drag toward a bloom destination travels on release.
 * r[verify nav.map-idiom]
 *
 *   node e2e/mapidiom_try.js
 */
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true });

const pages = {
    home: 'zzmi-home',
    north: 'zzmi-north',
    east: 'zzmi-east',
    deep: 'zzmi-deep',
};

async function seed(name, links) {
    await d.openPage(name);
    await d.eval(`(() => {
        const doc = __lit.doc;
        ${links.map((l, i) => `doc.page.upsertText('', '[[${l}]]', ${80 + i * 230}, 100, 28, 0.1, 0.3, 0.9, 1);`).join('\n        ')}
        doc.dirty();
        doc.flush();
    })()`);
    await d.waitForIdle();
}

async function currentName() {
    return d.eval(`__lit.doc?.name?.() ?? ''`);
}

async function mapOpen() {
    await d.eval(`__lit.agentOp('command', { id: 'page.graph' })`, true);
    await d.waitFor(`!!document.querySelector('.graphmap .gnode')`, { timeout: 15000, label: 'map laid out' });
}

async function pointOf(cls, name) {
    const p = await d.eval(`(() => {
        const want = ${JSON.stringify(name)};
        const el = [...document.querySelectorAll(${JSON.stringify(cls)})]
            .find((x) => (x.querySelector('title')?.textContent ?? '').startsWith(want + ' —'));
        const r = el?.querySelector('rect')?.getBoundingClientRect();
        return r ? { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height } : null;
    })()`);
    if (!p) throw new Error(`no map element ${cls} for ${name}`);
    return p;
}

try {
    await d.boot(BASE);

    // A tiny graph with an inner layer. `home` stays visible as the
    // current page; leaves fold out of the main drawing, so the bloom
    // petals are real destinations the base map does not already show.
    await seed(pages.home, [pages.north, pages.east]);
    await seed(pages.north, [pages.home, pages.deep]);
    await seed(pages.east, [pages.home]);
    await seed(pages.deep, [pages.north]);
    await d.openPage(pages.home);
    await mapOpen();
    check('map primitive renders page destinations', (await d.eval(`document.querySelectorAll('.graphmap .gnode').length`)) >= 1);

    const home = await pointOf('.gnode', pages.home);

    // A press-hold that never commits is a cancelled expedition: the
    // traveller appears, but release does not navigate and does not
    // close the map.
    await d.mouse('mousePressed', home.x, home.y);
    await elapse(260, 'the hold threshold that arms map travel');
    await d.mouse('mouseMoved', home.x + 20, home.y);
    await d.waitFor(`!!document.querySelector('.graphmap .traveler')`, { timeout: 2000, label: 'travel cursor visible' });
    check('hold-drag shows the travelling pointer', true);
    await d.mouse('mouseReleased', home.x + 20, home.y);
    await elapse(160, 'a cancelled travel release would start navigation synchronously');
    check('uncommitted release stays on the same page', (await currentName()) === pages.home, await currentName());
    check('cancelled travel leaves the map open', !!(await d.eval(`document.querySelector('.graphmap')`)));

    // Hover-hold blooms the next layer under the pointer. Move away and
    // back so the hover timer begins on a fresh real pointermove.
    await d.mouse('mouseMoved', home.x, Math.max(8, home.y - 56));
    await d.mouse('mouseMoved', home.x, home.y);
    await d.waitFor(`document.querySelectorAll('.graphmap .gbloompetal').length >= 2`, { timeout: 3000, label: 'hover-hold bloom' });
    const bloomCount = await d.eval(`document.querySelectorAll('.graphmap .gbloompetal').length`);
    check('hover-hold blooms linked destinations', bloomCount >= 2, `${bloomCount}`);
    const petal = await pointOf('.gbloompetal', pages.north);

    // Hold, drag out along the bloom route, release on the destination:
    // this is the travel gesture, not a plain click and not a pan.
    await d.mouse('mousePressed', home.x, home.y);
    await elapse(260, 'the hold threshold that arms map travel');
    for (const t of [0.25, 0.5, 0.75, 1]) {
        await d.mouse('mouseMoved', home.x + (petal.x - home.x) * t, home.y + (petal.y - home.y) * t);
        await elapse(20, 'one real pointermove step of the travel drag');
    }
    await d.waitFor(`!!document.querySelector('.graphmap .waytarget')`, { timeout: 2000, label: 'destination armed' });
    check('drag toward bloom destination arms it', true);
    await d.mouse('mouseReleased', petal.x, petal.y);
    await d.waitForPage(pages.north, { timeout: 10000 });
    check('release on the armed destination travels there', (await currentName()) === pages.north, await currentName());
    check('travel closes the map overlay', !(await d.eval(`document.querySelector('.graphmap')`)));

    // The old explicit activation remains available: reopening and
    // pressing a visible destination without dragging still opens it.
    // Pick whatever non-current destination the fold left visible —
    // `home` itself may legitimately fold away once it is no longer
    // current.
    await mapOpen();
    const fallback = await d.eval(`(() => {
        const el = [...document.querySelectorAll('.graphmap .gnode:not(.cur)')][0];
        const title = el?.querySelector('title')?.textContent ?? '';
        const r = el?.querySelector('rect')?.getBoundingClientRect();
        return r && title ? { name: title.split(' —')[0], x: r.left + r.width / 2, y: r.top + r.height / 2 } : null;
    })()`);
    if (fallback) {
        await d.click(fallback.x, fallback.y);
        await d.waitForPage(fallback.name, { timeout: 10000 });
        check('plain press on a destination remains a navigation fallback', (await currentName()) === fallback.name, await currentName());
    } else check('plain press on a destination remains a navigation fallback', false, 'no visible destination after reopen');
} catch (e) {
    failed++;
    console.log(`  FAIL ${e.message}`);
} finally {
    await d.close();
    closeVite();
}

console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
