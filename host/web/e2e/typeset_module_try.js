// ⚡/typeset-module: prose typesets from the standalone typeset module,
// so a page's first paragraph does not wait for the full literate-wasm
// module. The full module's wasm (host/wasm/pkg, not pkg-lite) is blocked
// at the network for the whole run; a prose card must still bake, and the
// typeset client must report that its own worker did it.
//
//   LIT_BASE=http://127.0.0.1:5173/ ../../tools/build-lock node e2e/typeset_module_try.js
//
// Needs host/typeset-wasm/pkg (`npm run wasm:typeset`).
// r[verify app.prose.typeset-module]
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

/// Fail every request for the full literate-wasm module. In bundled dev it
/// is `/assets/literate_wasm_bg-<hash>.wasm(.gz)`, the same prefix as the
/// boot (lite) module with another hash. The lite module loads first at
/// boot, so the first hash seen passes and every other one fails. The
/// service worker is bypassed so these requests reach the interception.
async function blockFullModule(drv) {
    await drv.send('Network.enable');
    await drv.send('Network.setBypassServiceWorker', { bypass: true });
    await drv.send('Fetch.enable', { patterns: [{ urlPattern: '*literate_wasm_bg-*' }] });
    const st = { lite: null, blocked: [] };
    drv.ws.addEventListener('message', (m) => {
        let msg;
        try { msg = JSON.parse(m.data); } catch { return; }
        if (msg.method !== 'Fetch.requestPaused') return;
        const { requestId, request } = msg.params;
        const hash = (request.url.match(/literate_wasm_bg-([^./]+)/) ?? [])[1];
        st.lite ??= hash;
        if (hash === st.lite) drv.send('Fetch.continueRequest', { requestId }).catch(() => {});
        else {
            st.blocked.push(request.url);
            drv.send('Fetch.failRequest', { requestId, errorReason: 'BlockedByClient' }).catch(() => {});
        }
    });
    return st;
}

try {
    const st = await blockFullModule(d);
    await d.boot(BASE);
    await d.openPage('zz-typeset-module');

    const id = await ev(`(() => {
        const id = __lit.doc.addCard(120, 900, 420, 'prose', '= Heading\\n\\nSome *bold* prose and $x^2 + 1$.');
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        return id;
    })()`);
    await d.waitFor(`!!__lit.proseBmp["${id}"]`, { label: 'prose bake landed', timeout: 60000 });
    const bake = await ev(`(() => { const b = __lit.proseBmp["${id}"]; return { svg: !!(b && b.svg), err: b && b.error }; })()`);
    check('the prose card baked with the full module blocked', bake.svg && !bake.err, JSON.stringify(bake));

    const tc = await ev(`(async () => { const m = await __lit.mod('typesetclient'); return { down: m.typesetClient.down }; })()`);
    check('the standalone typeset worker baked it (not marked down)', tc.down === false, JSON.stringify(tc));

    check('the boot (lite) module passed the block', !!st.lite, JSON.stringify(st));
    console.log(`  (full-module requests failed: ${st.blocked.length})`);
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close();
}

// Control: the same page with the typeset client switched off, so bakes go
// to the eval worker as they did before ⚡/typeset-module. With the full
// module blocked, the card must NOT bake: that shows the bake above came
// from the standalone module. (Blocking the typeset module's URL does not
// work as a control: Network.setBlockedURLs covers the page, and the
// typeset worker fetches its own module.)
const d2 = await Driver.launch();
try {
    const st2 = await blockFullModule(d2);
    await d2.boot(BASE);
    await d2.openPage('zz-typeset-module-control');
    await d2.eval(`(async () => { (await __lit.mod('typesetclient')).typesetClient.down = true; })()`, true);
    const id2 = await d2.eval(`(() => {
        const id = __lit.doc.addCard(120, 900, 420, 'prose', 'Control prose.');
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        return id;
    })()`, true);
    await new Promise((r) => setTimeout(r, 20000));
    const b2 = await d2.eval(`(() => { const b = __lit.proseBmp["${id2}"]; return !!(b && b.svg && !b.error); })()`, true);
    check('control: typeset worker off and the full module blocked, the card does not bake', b2 === false, String(b2));
    check('control: the eval worker did ask for the full module, and it failed', st2.blocked.length > 0, JSON.stringify(st2));
} catch (e) {
    check('control run', false, String(e?.stack ?? e));
} finally {
    await d2.close();
}

// Fallback: the typeset client off (`?typeset=eval`) and nothing blocked.
// Prose must still bake, in the eval worker, as it did before the split.
// r[verify app.prose.typeset-module.fallback]
const d3 = await Driver.launch();
try {
    await d3.boot(`${BASE}?typeset=eval`);
    await d3.openPage('zz-typeset-module-fallback');
    const id3 = await d3.eval(`(() => {
        const id = __lit.doc.addCard(120, 900, 420, 'prose', 'Fallback prose, $a^2 + b^2$.');
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        return id;
    })()`, true);
    await d3.waitFor(`!!__lit.proseBmp["${id3}"]`, { label: 'fallback bake landed', timeout: 120000 });
    const b3 = await d3.eval(`(async () => { const b = __lit.proseBmp["${id3}"]; const m = await __lit.mod('typesetclient'); return { svg: !!(b && b.svg), err: b && b.error, down: m.typesetClient.down }; })()`, true);
    check('fallback: with the typeset worker off, the eval worker bakes the card', b3.svg && !b3.err && b3.down === true, JSON.stringify(b3));
} catch (e) {
    check('fallback run', false, String(e?.stack ?? e));
} finally {
    await d3.close();
    await closeVite?.();
}
console.log(ok ? 'typeset module: all ok' : 'typeset module: FAILED');
process.exit(ok ? 0 : 1);
