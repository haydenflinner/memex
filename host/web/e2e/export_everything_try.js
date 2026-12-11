// Export everything, end to end in the browser (app/exportall.ts): two
// pages, one with a picture over the pointer line and an internal card,
// go out as one zip; the zip lists both pages, a .memex beside each .loro,
// the picture under files/, the indexes, the settings and the README,
// and no byte of a planted keycard. Import reads the same zip back as
// new pages named "-imported".
//
//   ../../tools/build-lock node e2e/export_everything_try.js
// r[verify app.export.all]
// r[verify app.export.all.files]
// r[verify app.export.all.import]
// r[verify app.export.all.no-secrets]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const driver = await Driver.launch();
let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};
const MARK = 'keycard-secret-marker-5d1e';
try {
    await driver.boot(BASE);
    await driver.openPage('exp-one');
    const tok = await driver.eval(
        `(async () => {
        const { storeBytes } = await __lit.mod('media');
        const png = new Uint8Array(9000);
        png.set([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10]);
        crypto.getRandomValues(png.subarray(8, 8000));
        const token = storeBytes(__lit.doc.page, png);
        __lit.doc.addCard(40, 40, 400, 'prose', '= Export one\\nplain words here');
        const inner = __lit.doc.addCard(40, 300, 400, 'prose', 'internal note');
        __lit.doc.setCardInternal(inner, true);
        __lit.doc.addCard(40, 500, 300, 'image', 'pic\\nimage image/png ' + token + '\\n');
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.doc.flush();
        return token;
    })()`,
        true,
    );
    await driver.openPage('ünï two');
    await driver.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'let two = 2'); __lit.doc.dirty(); __lit.syncCards(); __lit.doc.flush(); true`);
    await driver.eval(`localStorage.setItem('nina:keycard', '${MARK}'); localStorage.setItem('literate:theme', 'dark'); true`);

    const out = await driver.eval(
        `(async () => {
        delete window.showSaveFilePicker;
        let got = null;
        const click = HTMLAnchorElement.prototype.click;
        HTMLAnchorElement.prototype.click = function () {
            if (this.download?.endsWith('.zip')) got = fetch(this.href).then((r) => r.blob());
            else click.call(this);
        };
        const steps = [];
        try {
            const { exportEverything } = await __lit.mod('exportall');
            await exportEverything((m) => steps.push(m));
        } finally {
            HTMLAnchorElement.prototype.click = click;
        }
        const blob = await got;
        window.__zip = blob;
        const kit = await __lit.mod('exportkit');
        const read = async (at, len) => new Uint8Array(await blob.slice(at, at + len).arrayBuffer());
        const entries = await kit.zipEntries(read, blob.size);
        const text = async (n) => new TextDecoder().decode(await kit.zipEntryBytes(read, entries.find((e) => e.name === n)));
        const all = new Uint8Array(await blob.arrayBuffer());
        const hay = new TextDecoder('latin1').decode(all);
        const pages = JSON.parse(await text('pages/index.json'));
        const one = pages.find((p) => p.name === 'exp-one');
        const lit = one ? await text(one.lit) : '';
        let loroOk = false;
        if (one) loroOk = (await kit.zipEntryBytes(read, entries.find((e) => e.name === one.file))).length > 0;
        return {
            last: steps.at(-1),
            names: entries.map((e) => e.name),
            pages: pages.map((p) => p.name),
            lit,
            loroOk,
            files: JSON.parse(await text('files/index.json')),
            settings: JSON.parse(await text('settings.json')),
            readme: await text('README.txt'),
            shelf: JSON.parse(await text('shelf.json')),
            secret: hay.includes('${MARK}'),
        };
    })()`,
        true,
        120000,
    );
    ok('the export finishes and says so', /^exported \d+ pages? and \d+ files?/.test(out.last ?? ''), out.last);
    ok('both pages are in the zip', out.pages.includes('exp-one') && out.pages.includes('ünï two'), out.pages.join(', '));
    ok('a .loro and a .memex for each page', out.names.some((n) => n.endsWith('/exp-one.loro')) && out.names.some((n) => n.endsWith('/exp-one.lit')) && out.names.some((n) => n.normalize('NFC').endsWith('/ünï two.memex')), out.names.join(' '));
    ok('the .loro has bytes', out.loroOk);
    ok('the .memex reads the prose and leaves the internal card out', out.lit.includes('plain words here') && !out.lit.includes('internal note'), out.lit);
    const h = tok.slice('blob:'.length);
    ok('the picture is under files/ as a .png', out.names.includes(`files/${h}.png`), out.names.filter((n) => n.startsWith('files/')).join(' '));
    ok('files/index.json names the page that uses it', out.files[h]?.pages?.includes('exp-one'), JSON.stringify(out.files[h]));
    ok('settings.json carries the theme', out.settings['literate:theme'] === 'dark', JSON.stringify(out.settings));
    ok('no keycard in settings.json', !('nina:keycard' in out.settings) && !('nina:device' in out.settings));
    ok('no byte of the keycard anywhere in the zip', !out.secret);
    ok('the shelf lists the pages', Array.isArray(out.shelf.order) && out.shelf.order.length >= 2);
    ok('the README tells how to import and that the keycard stays out', /How to import it back/.test(out.readme) && /never exported/.test(out.readme));

    const imp = await driver.eval(
        `(async () => {
        window.confirm = () => true;
        const steps = [];
        const { importEverything } = await __lit.mod('exportall');
        await importEverything(new File([window.__zip], 'everything.zip'), (m) => steps.push(m));
        return { last: steps.at(-1), pages: __lit.pages.map((p) => p.name) };
    })()`,
        true,
        120000,
    );
    ok('the import finishes and says so', /^imported \d+ pages?/.test(imp.last ?? ''), imp.last);
    ok('imported pages land beside the originals', imp.pages.includes('exp-one-imported') && imp.pages.includes('ünï two-imported'), imp.pages.join(', '));
    await driver.openPage('exp-one-imported');
    ok('the imported page has its cards', await driver.eval(`__lit.doc.cards().some((c) => (c.text || '').includes('plain words here'))`));
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    failed = true;
} finally {
    await driver.close?.();
    close();
}
console.log(failed ? 'FAIL export_everything' : 'PASS export_everything');
process.exit(failed ? 1 : 0);
