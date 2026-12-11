// World props (docs/world.md): a `model` card carrying a `geo` line
// stands its payload in the world at that place — a scanned glb, a
// dropped obj — resting on the terrain. A card with no `geo` stays a
// page-local model. Esc comes back to the page.
//
//     node e2e/world_prop_try.js
//
// r[verify spot.world.prop]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const state = () => ev(`__lit.worldMode && __lit.worldMode.state()`);

// Sayulita — the same tile set world_try streams, warm in the byte cache.
const LAT = 20.8698, LON = -105.4409;

// A small pyramid, meters-ish. OBJ so no glb fixture has to live in the repo.
const OBJ = `v -1 0 -1
v 1 0 -1
v 1 0 1
v -1 0 1
v 0 2 0
f 1 2 3 4
f 1 2 5
f 2 3 5
f 3 4 5
f 4 1 5
`;

try {
    await d.boot(BASE);
    await ev(`(() => {
        const tok = __lit.doc.page.putBlob(new Uint8Array(Array.from(new TextEncoder().encode(${JSON.stringify(OBJ)}))));
        __lit.doc.addCard(200, 200, 360, 'model',
            'pyramid\\ngeo ${LAT} ${LON}\\nmodel obj ' + tok + '\\n');
        __lit.doc.addCard(200, 600, 360, 'model',
            'grounded\\nmodel obj ' + tok + '\\n');
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); return 'ok';
    })()`);

    // The card knows where it stands: the geo-ed model offers a
    // take-me-there chip, the plain one doesn't.
    check('the geo-ed card offers a world chip', await ev(`!![...document.querySelectorAll('.modelframe')]
        .find(f => f.querySelector('.modeltag')?.textContent === 'pyramid')?.querySelector('.propgeo')`));
    check('the geo-less card has none', await ev(`![...document.querySelectorAll('.modelframe')]
        .find(f => f.querySelector('.modeltag')?.textContent === 'grounded')?.querySelector('.propgeo')`));

    await ev(`location.hash = '#/@${LAT},${LON}'`);
    await d.waitFor(`!!(__lit.worldMode)`, { timeout: 150000, label: 'world mounted' });
    check('ground streams in', await ev(`(async () => {
        for (let i = 0; i < 900; i++) {
            const s = __lit.worldMode.state();
            if (s.tiles.filter((t) => t.ground).length >= 9) return true;
            await new Promise((r) => setTimeout(r, 100));
        }
        return false;
    })()`), JSON.stringify((await state())?.tiles));

    // The prop index fills lazily through propScan, then the sync tick
    // stands the card where its `geo` put it.
    check('the geo-ed model stands in the world', await ev(`(async () => {
        for (let i = 0; i < 600; i++) {
            const s = __lit.worldMode.state();
            const p = s.props.find((x) => x.card === 'pyramid');
            if (p && p.placed && p.loaded) return p;
            await new Promise((r) => setTimeout(r, 100));
        }
        return null;
    })()`).then((p) => p && Math.abs(p.lat - LAT) < 1e-4 && Math.abs(p.lon - LON) < 1e-4),
        JSON.stringify((await state())?.props));
    check('a geo-less model card is not a prop', await ev(`__lit.worldMode.state().props.every((x) => x.card !== 'grounded')`));

    // A re-bake lands a new blob: the prop must reload in place
    // (the index's token changes, the world swaps the mesh).
    const tok0 = (await state()).props.find((x) => x.card === 'pyramid')?.token;
    await ev(`(async () => {
        // A comment byte makes a new blob hash — content-addressed
        // storage needs different bytes for a different token.
        const tok = __lit.doc.page.putBlob(new Uint8Array(Array.from(new TextEncoder().encode(${JSON.stringify(OBJ + '\n# rebake\n')}))));
        const c = __lit.cards.find((x) => x.kind === 'model' && x.text.split('\\n', 1)[0].trim() === 'pyramid');
        const i = c.text.split('\\n').findIndex((l) => /^model\\s+\\S+\\s+\\S+$/.test(l.trim()));
        let at = 0; const lines = c.text.split('\\n');
        for (let k = 0; k < i; k++) at += lines[k].length + 1;
        __lit.doc.page.spliceCard(c.id, at, lines[i].length + 1, 'model obj ' + tok + '\\n');
        __lit.doc.dirty(); __lit.syncCards();
        return true;
    })()`);
    check('a new payload reloads the prop in place', await ev(`(async () => {
        for (let i = 0; i < 300; i++) {
            const p = __lit.worldMode.state().props.find((x) => x.card === 'pyramid');
            if (p && p.token !== ${JSON.stringify(tok0)} && p.placed && p.loaded && !p.failed) return true;
            await new Promise((r) => setTimeout(r, 100));
        }
        return false;
    })()`).then(async (re) => re && (await state()).props.find((x) => x.card === 'pyramid')?.token !== tok0));

    await ev(`document.querySelector('.worldmode').focus()`);
    await d.key('Escape');
    check('esc leaves the world', await ev(`(async () => {
        for (let i = 0; i < 100; i++) {
            if (!__lit.worldMode) return true;
            await new Promise((r) => setTimeout(r, 100));
        }
        return false;
    })()`));
} catch (e) {
    ok = false;
    console.log(`  FAIL threw — ${e?.stack ?? e}`);
} finally {
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
