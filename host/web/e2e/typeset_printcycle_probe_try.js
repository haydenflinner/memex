// Reproduce the print card's exact worker lifecycle without its DOM:
// dense leaf compile → PDF decode/retention → embedded-PDF imposition
// compile → worker reset → edited dense leaf compile. Each step records
// client and worker trace events so the missing transition is explicit.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { readFileSync, writeFileSync } from 'node:fs';
import { composeImposition, composePamphletV14, expandSourceNotes, repairedParagraphs, V14_TLDR_ROWS } from '../src/printprojkit.ts';

const { base: BASE, close: closeVite } = process.env.LIT_BASE
    ? { base: process.env.LIT_BASE, close: () => {} }
    : await serve();
const repo = new URL('../../../', import.meta.url).pathname;
const root = repo + 'tools/paperprint/';
const names = ['scan1-print.jpg', 'scan2-print.jpg', 'vannevar-qr.svg', 'provenance-qr.svg', 'opening-flora.svg', 'registration-flower.svg',
    ...Array.from({ length: 13 }, (_, i) => i + 3).filter((n) => n !== 14).map((n) => `flora-${n}.png`)];
const files = Object.fromEntries(names.map((n) => [n, readFileSync(root + n).toString('base64')]));
const source = composePamphletV14({
    paragraphs: repairedParagraphs(readFileSync(root + 'modest.paragraphs.json', 'utf8'), readFileSync(root + 'repairs.json', 'utf8')),
    notes: expandSourceNotes(readFileSync(root + 'modest.paragraphs.json', 'utf8')),
    tldr: V14_TLDR_ROWS,
    template: readFileSync(root + 'pamphlet-template.typ', 'utf8'),
    openingPrelude: readFileSync(repo + 'host/web/src/opening-prelude.typ', 'utf8'),
}, true);
const imposedSource = composeImposition();
const payload = JSON.stringify({ source, files, imposedSource, registration: files['registration-flower.svg'] });
const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.eval(`window.__printcycleprobe = JSON.parse(${JSON.stringify(payload)}); window.__printcycleevents = []; true`);
    const out = await driver.eval(`(async () => {
        const p = window.__printcycleprobe;
        const events = window.__printcycleevents;
        const memory = () => performance.memory ? { used: performance.memory.usedJSHeapSize, total: performance.memory.totalJSHeapSize } : null;
        const decodePdf = (b64) => {
            const bin = atob(b64);
            const bytes = new Uint8Array(bin.length);
            for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
            return URL.createObjectURL(new Blob([bytes], { type: 'application/pdf' }));
        };
        const call = async (label, source, filesJson) => {
            const before = events.length;
            const t = performance.now();
            let settled = false, value = null, error = null;
            const promise = __lit.typesetClient.typesetPrint(source, filesJson, (ev) => events.push({ label, ...ev }))
                .then((json) => { settled = true; value = json; })
                .catch((e) => { settled = true; error = String(e?.message ?? e); });
            await Promise.race([promise, new Promise((resolve) => setTimeout(resolve, 15000))]);
            return { label, settled, error, ms: Math.round(performance.now() - t), value, events: events.slice(before), memory: memory() };
        };
        const summarize = (r) => ({
            label: r.label, settled: r.settled, error: r.error, ms: r.ms,
            stages: r.events.map((e) => e.stage), memory: r.memory,
            jsonChars: r.value?.length ?? 0,
        });
        const steps = [];
        const filesJson = JSON.stringify(p.files);

        const leaf0 = await call('leaf0', p.source, filesJson);
        steps.push({ ...summarize(leaf0), events: leaf0.events });
        if (!leaf0.settled || leaf0.error) return { steps };
        const out0 = JSON.parse(leaf0.value);
        window.__cyclePages = out0.pages;
        window.__cyclePdfUrl = decodePdf(out0.pdf);

        const imposedFiles = JSON.stringify({ 'pamphlet.pdf': out0.pdf, 'registration-flower.svg': p.registration });
        const imp0 = await call('imposition0', p.imposedSource, imposedFiles);
        steps.push({ ...summarize(imp0), events: imp0.events });
        if (!imp0.settled || imp0.error) return { steps };
        const im0 = JSON.parse(imp0.value);
        window.__cycleImposedUrl = decodePdf(im0.pdf);

        __lit.typesetClient.restartAfterPrint();
        events.push({ label: 'reset', stage: 'restart-after-print', at: Math.round(performance.now()) });

        const edited = p.source.replace('MELANCHOLY', 'LIVINGLY');
        const leaf1 = await call('leaf1-edited', edited, filesJson);
        steps.push({ ...summarize(leaf1), events: leaf1.events });
        if (leaf1.settled && leaf1.value) {
            const out1 = JSON.parse(leaf1.value);
            window.__cyclePages1 = out1.pages;
        }
        return { steps, finalMemory: memory() };
    })()`, true, 70000);
    for (const s of out.steps) console.log(s.label, JSON.stringify({ settled: s.settled, error: s.error, ms: s.ms, stages: s.stages, jsonChars: s.jsonChars, memory: s.memory }));
    writeFileSync('/tmp/typeset-printcycle-probe.json', JSON.stringify(out, null, 2));
    if (out.steps.some((s) => !s.settled || s.error)) process.exitCode = 1;
} finally {
    await driver.close();
    await closeVite();
}
