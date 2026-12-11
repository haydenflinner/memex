// Day report: a git-derived native Nina page keeps the full ledger as
// machine evidence on screen while print becomes exactly one dense letter
// sheet. PDF evidence is browser print emulation, not a physical print job.
// r[verify app.internal.exports] r[verify app.internal.space]
// The resize proof writes the page; keep the run out of the shared hub so
// the next run mints the bundle afresh rather than reopening that mutation.
process.env.LIT_DEVNET_HUB ??= 'off';
import { spawnSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const { base: BASE, close } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (body) => d.eval(body, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));
const zoomId = `__lit.cards.find((c) => c.props?.name === "zoom-call")?.id`;
const faceText = `(document.querySelector('[data-card-id="' + ${zoomId} + '"] .kindsvg')?.textContent ?? '')`;

async function resizeZoom(w, h = 164) {
    await json(`
        const c = __lit.cards.find((c) => c.props?.name === "zoom-call");
        __lit.doc.setCardRect(c.id, c.x, c.y, ${w}, ${h});
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        await new Promise(r => setTimeout(r, 250));
        return true;`);
}

async function densityAudit() {
    return json(`
        const c = __lit.cards.find((c) => c.props?.name === "zoom-call");
        const st = __lit.kindFaces();
        return { audit: st.density?.[c.id] ?? null, fault: st.fault, kinds: st.kinds?.map((k) => k.kind) ?? [] };`);
}

try {
    const gen = spawnSync('node', ['scripts/dayreport.mjs', '2026-12-06', '--rev', '862ddfcdb', '--check'], {
        cwd: web,
        encoding: 'utf8',
    });
    check('the committed report source regenerates byte-for-byte from git', gen.status === 0, (gen.stderr || gen.stdout).trim());

    await d.boot(`${BASE}?demo`);
    await ev(`localStorage.setItem("literate:theme", "dark")`);
    await d.send('Page.reload', {});
    await d.waitForApp({ timeout: 120000 });
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ['parts/day-report'] })`, true, 240000);
    await d.openPage('parts/day-report', { timeout: 120000 });
    await d.waitFor(`!!${zoomId}`, { timeout: 30000, label: 'day-report zoomlane card minted' });

    await d.waitFor(`(() => {
        const visible = __lit.cards.filter((c) => c.kind === "prose" && c.x < 1700);
        return visible.length === 10 && visible.every((c) => !!__lit.proseBmp[c.id]?.svg);
    })()`, { timeout: 120000, label: 'all visible day-report prose baked' });

    const evidence = await json(`
        const ledger = __lit.cards.find((c) => c.kind === "data" && c.text.startsWith("commit_ledger"));
        const devlogs = __lit.cards.find((c) => c.kind === "data" && c.text.startsWith("devlog_index"));
        const provenance = __lit.cards.find((c) => c.kind === "data" && c.text.startsWith("generation_provenance"));
        return {
            ledgerInternal: !!ledger?.internal,
            rows: ledger ? ledger.text.split('\\n').length - 2 : 0,
            secondRow: ledger?.text.includes("Let the operator hook attest recovered caller proof") ?? false,
            devlogs: devlogs ? devlogs.text.split('\\n').length - 2 : 0,
            provenance: provenance?.text.includes('ledger_sha256,255328f410dd0a55b0dcea1c27dbe3104181dc8607b42b31acb96993f9dc3150') ?? false,
        };`);
    check('the full 168-row commit ledger stays on the page as internal data', evidence.ledgerInternal && evidence.rows === 168 && evidence.secondRow, JSON.stringify(evidence));
    check('the broader devlog scan and deterministic provenance stay machine-side', evidence.devlogs === 29 && evidence.provenance, JSON.stringify(evidence));

    const initialFace = await d.settle(faceText, (t) => t.includes('CALL') && !t.includes('browser-to-browser'), { timeout: 20000 });
    check('the frozen narrow strip begins at token ontology', initialFace.includes('CALL') && !initialFace.includes('browser-to-browser'), initialFace);
    const density0 = await densityAudit();
    check(
        'the host density resolver audits the token ontology on screen',
        density0.audit?.variant === 'token' && density0.audit?.medium === 'screen' && density0.audit?.value > 0 && density0.kinds.includes('zoomlane') && !density0.fault,
        JSON.stringify(density0),
    );
    const originalW = await json(`const c = __lit.cards.find((c) => c.props?.name === "zoom-call"); return Math.round(c.w);`);

    const overlaps = await json(`
        const rs = [...document.querySelectorAll('.card[data-card-id]')].map((el) => {
            const c = __lit.cards.find((k) => k.id === el.dataset.cardId);
            return c && !c.internal && c.x < 1700 && c.kind !== 'paper' ? { id: c.kind + ':' + (c.props?.name ?? c.text.split('\\n')[0].slice(0, 18)), x: c.x, y: c.y, w: c.w, h: el.offsetHeight } : null;
        }).filter(Boolean);
        const bad = [];
        for (let i = 0; i < rs.length; i++) for (let j = i + 1; j < rs.length; j++) {
            const a = rs[i], b = rs[j];
            const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
            const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
            if (ox > 4 && oy > 4) bad.push([a.id, b.id, Math.round(ox), Math.round(oy)]);
        }
        return { count: rs.length, bad, rows: rs.map((r) => [r.id, Math.round(r.y), Math.round(r.h), Math.round(r.y + r.h)]), bottom: Math.max(...rs.map((r) => r.y + r.h)) };`);
    check('the dense screen layout does not overlap its cards', overlaps.bad.length === 0, JSON.stringify(overlaps));
    check('the visible ontology stays inside one letter sheet', overlaps.bottom < 2200, JSON.stringify(overlaps));

    await resizeZoom(470);
    const wide = await d.settle(faceText, (t) => t.includes('browser-to-browser') && t.includes('460c7a485'), { timeout: 20000 });
    check('widening a lane token grows outcome and proof ontology', wide.includes('native calling') && wide.includes('browser-to-browser') && wide.includes('460c7a485'), wide);
    const densityWide = await densityAudit();
    check('the wide lane resolves through the declared full variant', densityWide.audit?.variant === 'full', JSON.stringify(densityWide.audit));

    await resizeZoom(300);
    const mid = await d.settle(faceText, (t) => t.includes('browser-to-browser') && !t.includes('460c7a485'), { timeout: 20000 });
    check('middle allotted space drops proof but keeps the claim', mid.includes('native calling') && mid.includes('browser-to-browser') && !mid.includes('460c7a485'), mid);
    const densityMid = await densityAudit();
    check('the middle lane resolves through the declared summary variant', densityMid.audit?.variant === 'summary', JSON.stringify(densityMid.audit));

    await resizeZoom(originalW);
    const narrow = await d.settle(faceText, (t) => t.includes('CALL') && !t.includes('browser-to-browser'), { timeout: 20000 });
    check('restoring the authored width returns to token ontology', narrow.includes('CALL') && !narrow.includes('browser-to-browser'), narrow);

    const print = await json(`
        window.print = () => {};
        await __lit.printPage();
        await new Promise(r => setTimeout(r, 1500));
        const ps = document.getElementById("print-sheet");
        const sheets = ps ? [...ps.querySelectorAll(".psheet")] : [];
        const text = sheets.map((s) => s.textContent ?? '').join('\\n');
        return {
            theme: __lit.theme,
            sheets: sheets.length,
            chrome: ps ? ps.querySelectorAll(".pagetitle, .pagecut, .cardbar, .cardgrip, .pageface, .pageeye, .cm-editor, button, input").length : -1,
            contentLinks: ps ? ps.querySelectorAll(".proselink, a").length : -1,
            text,
            internal: text.includes("Let the operator hook attest recovered caller proof"),
            count: text.includes("168 = 30 Record"),
            title: text.includes("Nina day report"),
            regen: text.includes("node host/web/scripts/dayreport.mjs"),
            density: text.includes("Density seam"),
            zoomToken: text.includes("CALL"),
            zoomFaces: ps ? ps.querySelectorAll(".kindsvg").length : -1,
            truesize: !!ps?.classList.contains("truesize"),
            pageRule: document.getElementById("truesize-page")?.textContent ?? "",
            ruleSize: (document.getElementById("truesize-page")?.textContent.match(/size: ([\\d.]+)mm ([\\d.]+)mm/) ?? []).slice(1).map(Number),
        };`);
    check('print switches the dark page to light ink', print.theme === 'light', print.theme);
    check('the report prints as exactly one true letter sheet', print.sheets === 1 && print.truesize && Math.abs((print.ruleSize?.[0] ?? 0) - 215.9) < 0.2 && Math.abs((print.ruleSize?.[1] ?? 0) - 279.4) < 0.2, JSON.stringify({ sheets: print.sheets, rule: print.pageRule, truesize: print.truesize }));
    check('the print carries the compressed report and regeneration contract', print.title && print.count && print.regen && print.density, print.text.slice(0, 500));
    check('the token strip survives as print ink', print.zoomToken && print.zoomFaces === 10, JSON.stringify({ zoomToken: print.zoomToken, zoomFaces: print.zoomFaces }));
    check('interactive chrome drops away on paper', print.chrome === 0, String(print.chrome));
    check('evidence links remain content links in the print DOM', print.contentLinks > 20, String(print.contentLinks));
    check('the internal 168-row ledger stays out of the paper ontology', !print.internal, 'full ledger row appeared in print');

    const pdf = await d.send('Page.printToPDF', { printBackground: true, preferCSSPageSize: true }, { timeout: 120000 });
    const bytes = Buffer.from(pdf.data, 'base64');
    writeFileSync('/tmp/dayreport-print.pdf', bytes);
    const pages = (bytes.toString('latin1').match(/\/Type\s*\/Page[^s]/g) ?? []).length;
    check('browser print emulation produces a one-page PDF', pages === 1 && bytes.length > 10000, `pages=${pages} bytes=${bytes.length}`);

    const after = await json(`window.dispatchEvent(new Event("afterprint")); await new Promise(r => setTimeout(r, 500));
        return { theme: __lit.theme, gone: !document.getElementById("print-sheet") };`);
    check('afterprint restores dark mode and removes the sheet', after.theme === 'dark' && after.gone, JSON.stringify(after));
} catch (e) {
    console.error(e?.stack ?? e);
    ok = false;
} finally {
    for (const e of d.consoleErrors) console.log('console.error:', e);
    await d.close();
    await close();
}
console.log(ok ? 'day report: all passed' : 'day report: FAILED');
process.exit(ok ? 0 : 1);
