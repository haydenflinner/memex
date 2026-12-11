// Incremental autosave (src/pagetail.ts, docs/warc.md Stage 1.5): after
// a page's first full save, edits persist as small update frames in the
// `literate-tail` database instead of re-encoding the whole snapshot;
// a reload reads base + tail back; deleting history forces a full base
// and clears the tail.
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

try {
    await d.boot(BASE);
    await d.openPage('zz-tail');
    const card = await ev(`(() => {
        const id = __lit.doc.page.addCard(0, 0, 400, 'code', 'fn main() {}\\n');
        __lit.doc.dirty(); __lit.syncCards(); return id;
    })()`);
    // a 512 KB incompressible blob, today's snapshot carries it twice
    await ev(`(() => {
        let x = 0x9e3779b9; const b = new Uint8Array(512 * 1024);
        for (let i = 0; i < b.length; i++) { x ^= x << 13; x ^= x >>> 17; x ^= x << 5; b[i] = x & 255; }
        const tok = __lit.doc.page.putBlob(b);
        __lit.doc.page.addCard(0, 400, 200, 'image', 'pic\\nimage image/png ' + tok + '\\n');
        __lit.doc.dirty();
    })()`);
    await ev(`__lit.doc.flush()`);
    await d.waitForIdle();
    // Opening the page wrote its full base; the blob then lands once,
    // as one delta, and that delta is past a quarter of the base, so
    // the next save compacts.
    const t0 = await ev(`__lit.tailStats()`);
    // (whether the base landed before the blob is timing; either way the
    // blob is never in the tail twice)
    check('the blob is written once, not per save', t0.bytes < 600 * 1024, JSON.stringify(t0));

    for (let i = 0; i < 12; i++) {
        await ev(`(() => { __lit.doc.page.spliceCard('${card}', 0, 0, '// e${i}\\n'); __lit.doc.dirty(); __lit.doc.flush(); })()`);
        await d.waitForIdle();
    }
    const t1 = await ev(`__lit.tailStats()`);
    check('a big tail compacts, then edits append small frames', t1.frames >= 10 && t1.frames <= 12, JSON.stringify(t1));
    check('tail stays small next to a 512 KB blob', t1.bytes < 16 * 1024, JSON.stringify(t1));

    // a real reload (a same-URL hash navigation keeps the JS context)
    await d.eval('window.__preReload = 1');
    await d.send('Page.reload', {});
    await d.waitFor(`!window.__preReload && !!(window.__lit && __lit.cards !== undefined)`, { timeout: 120000, label: 'reloaded app booted' });
    await d.openPage('zz-tail');
    const text = await ev(`__lit.doc.cards().find(c => c.id === '${card}')?.text ?? ''`);
    check('reload reads base + tail', text.startsWith('// e11\n// e10\n'), JSON.stringify(text.slice(0, 40)));
    const blobBack = await ev(`(() => { const c = __lit.doc.cards().find(c => c.kind === 'image'); const m = /blob:[0-9a-f]{64}/.exec(c?.text ?? ''); return m ? (__lit.doc.page.blob(m[0])?.length ?? 0) : 0; })()`);
    check('blob survives reload', blobBack === 512 * 1024, String(blobBack));

    // one more edit after reload: a new session's first save is full,
    // which compacts the previous session's tail away
    await ev(`(() => { __lit.doc.page.spliceCard('${card}', 0, 0, '// after\\n'); __lit.doc.dirty(); __lit.doc.flush(); })()`);
    await d.waitForIdle();
    await d.poll(`__lit.tailStats().then(t => t.frames === 0)`, Boolean, { timeout: 5000 }).catch(() => {});
    const t2 = await ev(`__lit.tailStats()`);
    check("new session's first save compacts the old tail", t2.frames === 0, JSON.stringify(t2));

    await ev(`(() => { __lit.doc.page.spliceCard('${card}', 0, 0, '// t\\n'); __lit.doc.dirty(); __lit.doc.flush(); })()`);
    await d.waitForIdle();
    await ev(`__lit.doc.deleteHistory()`);
    await d.waitForIdle();
    await d.poll(`__lit.tailStats().then(t => t.frames === 0)`, Boolean, { timeout: 5000 }).catch(() => {});
    const t3 = await ev(`__lit.tailStats()`);
    check('delete history writes a full base and clears the tail', t3.frames === 0, JSON.stringify(t3));
    // a real reload (a same-URL hash navigation keeps the JS context)
    await d.eval('window.__preReload = 1');
    await d.send('Page.reload', {});
    await d.waitFor(`!window.__preReload && !!(window.__lit && __lit.cards !== undefined)`, { timeout: 120000, label: 'reloaded app booted' });
    await d.openPage('zz-tail');
    const text2 = await ev(`__lit.doc.cards().find(c => c.id === '${card}')?.text ?? ''`);
    check('trimmed page reloads', text2.startsWith('// t\n// after\n'), JSON.stringify(text2.slice(0, 30)));
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'PASS autosave_tail' : 'FAIL autosave_tail');
process.exit(ok ? 0 : 1);
