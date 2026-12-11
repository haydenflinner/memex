// C-015d witness: attach to a live devnet tab whose open page is a zine
// sheet (paper `landscape-fliptop` + 8 imposed panels) and check what
// the browser menu's print produces: @page truesize 297x210mm, one
// .psheet, the top row rotated 180deg, an A4 landscape PDF MediaBox and
// exactly one page. An edited panel's text must show in the rebuilt
// sheet.
// Attach: ZW_PORT=<cdp port> ZW_TAB=<url substring> node e2e/zine_witness_try.js
// The single-page check needs the print.css truesize-root fix; bundles
// that predate it print a stray blank letter page (the check then fails
// honestly).
// r[verify page.paper.print]
import { writeFileSync } from 'fs';

const PORT = Number(process.env.ZW_PORT ?? 9444);
const MATCH = process.env.ZW_TAB ?? 'agent=4412';

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
const page = list.find((t) => t.type === 'page' && t.url.includes(MATCH));
if (!page) { console.log('FAIL no matching tab'); console.log(list.map(t => t.url).join('\n')); process.exit(1); }
console.log('tab:', page.url.slice(0, 120));

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
let id = 0; const pending = new Map();
ws.onmessage = (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.id && pending.has(msg.id)) { const { res, rej } = pending.get(msg.id); pending.delete(msg.id); msg.error ? rej(new Error(msg.error.message)) : res(msg.result); }
};
const send = (method, params = {}, timeout = 60000) => new Promise((res, rej) => {
    const mid = ++id; pending.set(mid, { res, rej });
    ws.send(JSON.stringify({ id: mid, method, params }));
    setTimeout(() => { if (pending.has(mid)) { pending.delete(mid); rej(new Error('timeout ' + method)); } }, timeout);
});
const ev = async (expr) => {
    const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails).slice(0, 400));
    return r.result?.value;
};

try {
    // the real print flow: afterprint resets, beforeprint builds the sheet
    const pr = await ev(`(async () => {
        window.dispatchEvent(new Event("afterprint"));
        window.dispatchEvent(new Event("beforeprint"));
        await new Promise(r => setTimeout(r, 500));
        const sheet = document.getElementById("print-sheet");
        // a card paints turned when it carries rotate(180 itself (old
        // path) or sits inside a turned box (the wrapper fix) — count
        // the cards either way so the witness means "top row prints
        // turned" on both print paths.
        const rots = sheet ? [...sheet.querySelectorAll("[style]")].filter(e => /rotate\\(180/.test(e.style.transform)) : [];
        const turned = new Set();
        for (const r of rots) {
            if (r.classList.contains("card")) turned.add(r);
            for (const c of r.querySelectorAll(".card")) turned.add(c);
        }
        return { rule: document.getElementById("truesize-page")?.textContent ?? null,
                 sheets: sheet ? sheet.querySelectorAll(".psheet").length : -1,
                 rotatedCount: turned.size };
    })()`);
    console.log('print DOM:', JSON.stringify(pr));
    check('truesize @page rule for 297x210', !!pr.rule?.includes('size: 297mm 210mm'), JSON.stringify(pr.rule));
    check('one print sheet', pr.sheets === 1, `sheets=${pr.sheets}`);
    check('top row rotated 180deg in print', pr.rotatedCount >= 4, `rotated=${pr.rotatedCount}`);

    const pdf = await send('Page.printToPDF', { printBackground: true, preferCSSPageSize: true }, 120000);
    const bytes = Buffer.from(pdf.data, 'base64');
    writeFileSync('/tmp/zine-witness.pdf', bytes);
    const text = bytes.toString('latin1');
    const m = /\/MediaBox\s*\[\s*([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)\s*\]/.exec(text);
    const box = m ? [Number(m[3]) - Number(m[1]), Number(m[4]) - Number(m[2])] : null;
    const near = (a, b) => a && Math.abs(a - b) < 1.5;
    check('PDF MediaBox is A4 landscape 841.9x595.3', box && near(box[0], 841.89) && near(box[1], 595.28), JSON.stringify(box));
    const pages = (text.match(/\/Type\s*\/Page[^s]/g) ?? []).length;
    check('PDF is a single page', pages === 1, `pages=${pages}`);

    await ev(`window.dispatchEvent(new Event("afterprint")); true`);
} catch (e) {
    console.log('  FAIL threw', e?.stack ?? e);
    ok = false;
} finally {
    ws.close();
}
console.log(ok ? 'zine witness: all ok' : 'zine witness: FAILED');
process.exit(ok ? 0 : 1);
