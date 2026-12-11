// Keep the eval-world book in step between a running app and the repo.
//
// The book is written inside Nina, so its history, editor and runtime
// get used. The browser is not a safe place to keep it: a cleared
// profile loses the pages. The repo holds two files for each page:
//
//   src/assets/evalworld/<leaf>.loro   the Loro document, history included
//   evalworld/<leaf>.lina             its source, for grep, diff, the
//                                      native runner and the corpus test
//
// The bundle bakes every .loro in that folder into a fresh world
// (bundle.ts, EVALWORLD), so the repo is the durable copy.
//
//   node scripts/pages-sync.mjs push [leaf…]   .lina files → app pages
//   node scripts/pages-sync.mjs pull [leaf…]   app pages → .loro + .lina
//   node scripts/pages-sync.mjs bake [leaf…]   .lina files → .loro, no app
//
// `bake` is `push` then `pull` without a browser: it loads each .loro
// with the node wasm package, applies the same line diff to its code
// card, and writes the .loro back. A language sweep edits the .lina
// files; `bake` carries the sweep into the pages the bundle ships
// (test/bundlecompile.test.ts fails while they differ).
//
// `push` opens (or makes) the page `evalworld/<leaf>` and edits its
// code card to match the file. The edit is a line diff: one splice for
// each run of changed lines, through the same document path a typed
// edit takes, so the page's history records what changed and not a
// whole-card rewrite.
// `pull` saves each page's document and source.
//
// Two guards, both learned the hard way. `push` waits until the app
// has finished forging its bundle: a fresh world rebuilds every
// shipped page at start, and a baked page forged after an edit
// replaces that edit. It then reads every page back and fails if one
// does not match its file. `pull` refuses to overwrite a `.lina` file
// that is newer than its `.loro` and differs from the app: that file
// holds edits nobody pushed. `--force` overrides.
//
// `pull` deletes a page's `save` cards before it saves the document: a
// save card is what a game kept while it was played here (an
// eval-world Place), and a shipped page starts from its own code.
// `--keep-saves` leaves them in.
//
// The app is reached through a live session (`node e2e/live.js --port
// 7411`, the default here) with `--live PORT`, or for `pull` through
// the agent bridge with `--bridge PORT`.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';

const web = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const verb = args.shift();
let live = 7411;
let bridge = null;
let force = false;
let keepSaves = false;
const ns = 'evalworld';
const want = [];
for (let i = 0; i < args.length; i++) {
    if (args[i] === '--live') live = Number(args[++i]);
    else if (args[i] === '--force') force = true;
    else if (args[i] === '--keep-saves') keepSaves = true;
    else if (args[i] === '--bridge') bridge = Number(args[++i]);
    else want.push(args[i]);
}
if (verb !== 'push' && verb !== 'pull' && verb !== 'bake') {
    console.error('usage: pages-sync.mjs push|pull|bake [leaf…] [--live PORT | --bridge PORT]');
    process.exit(2);
}
const loroDir = path.join(web, 'src/assets', ns);
const srcDir = path.join(web, ns);

/// Run a function body in the app page and return its value.
async function inPage(body) {
    const r = await fetch(`http://127.0.0.1:${live}/eval`, { method: 'POST', body });
    const j = await r.json();
    if (j.error) throw new Error(j.error);
    return j.value;
}
async function issue(op, a = {}) {
    const r = await fetch(`http://127.0.0.1:${bridge}/agent/issue`, {
        method: 'POST',
        headers: bridgeHeaders(bridge),
        body: JSON.stringify({ op, args: a, ms: 60_000 }),
    });
    const j = await r.json();
    if (!j.ok) throw new Error(`${op}: ${j.error}`);
    return j.result;
}
const leafOf = (n) => n.slice(n.lastIndexOf('/') + 1);
const fileText = (leaf) => fs.readFileSync(path.join(srcDir, `${leaf}.lina`), 'utf8').replace(/\n+$/, '');
const openBody = (name) => `
    const name = ${JSON.stringify(name)};
    if (__lit.doc.name().toLowerCase() !== name.toLowerCase()) await __lit.openPage(name);
    for (let i = 0; i < 100 && __lit.doc.name().toLowerCase() !== name.toLowerCase(); i++) await new Promise((r) => setTimeout(r, 100));
    if (__lit.doc.name().toLowerCase() !== name.toLowerCase()) throw new Error('could not open ' + name + ', on ' + __lit.doc.name());
`;

/// Wait until the app's page list stops growing: the bundle forge is
/// done and will not replace a page under an edit.
async function settled() {
    let last = -1;
    let still = 0;
    for (let i = 0; i < 240 && still < 6; i++) {
        const n = await inPage('return __lit.pages.length');
        still = n === last && n > 50 ? still + 1 : 0;
        last = n;
        await new Promise((r) => setTimeout(r, 1000));
    }
    if (still < 6) throw new Error(`the app's page list never settled (${last} pages)`);
}

/// The splices that turn `a` into `b`, last one first, so each can be
/// applied in turn. A line diff: one splice for each run of lines that
/// changed. The page's history then records the lines an edit touched,
/// and not one span from the first change to the last. Runs in the
/// page, so it uses nothing from this file.
function lineSplices(a, b) {
    if (a === b) return [];
    // a line with its newline, so a splice needs no newline cases
    const cut = (t) => t.match(/[^\n]*\n|[^\n]+$/g) ?? [];
    const al = cut(a);
    const bl = cut(b);
    let p = 0;
    while (p < al.length && p < bl.length && al[p] === bl[p]) p++;
    let s = 0;
    while (s < al.length - p && s < bl.length - p && al[al.length - 1 - s] === bl[bl.length - 1 - s]) s++;
    const n = al.length - p - s;
    const m = bl.length - p - s;
    const starts = [0];
    for (const l of al) starts.push(starts[starts.length - 1] + l.length);
    const one = (i, j, k, l) => ({ index: starts[i], del: starts[j] - starts[i], ins: bl.slice(k, l).join('') });
    // Too big for a table: one splice over the part that differs.
    if (n * m > 4000000) return [one(p, p + n, p, p + m)];
    // longest common run of lines, from the end
    const w = m + 1;
    const t = new Int32Array((n + 1) * w);
    for (let i = n - 1; i >= 0; i--)
        for (let j = m - 1; j >= 0; j--)
            t[i * w + j] = al[p + i] === bl[p + j] ? t[(i + 1) * w + j + 1] + 1 : Math.max(t[(i + 1) * w + j], t[i * w + j + 1]);
    const out = [];
    let i = 0, j = 0, hi = -1, hj = -1;
    const close = () => {
        if (hi >= 0) out.push(one(p + hi, p + i, p + hj, p + j));
        hi = -1;
    };
    while (i < n || j < m) {
        if (i < n && j < m && al[p + i] === bl[p + j]) {
            close();
            i++;
            j++;
        } else {
            if (hi < 0) { hi = i; hj = j; }
            if (j >= m || (i < n && t[(i + 1) * w + j] >= t[i * w + j + 1])) i++;
            else j++;
        }
    }
    close();
    return out.reverse();
}

if (verb === 'bake') {
    const { default: init, PageHandle } = await import(path.join(web, '../wasm/pkg/literate_wasm.js'));
    await init({ module_or_path: fs.readFileSync(path.join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
    const leaves = fs
        .readdirSync(loroDir)
        .filter((f) => f.endsWith('.loro'))
        .map((f) => f.slice(0, -'.loro'.length))
        .filter((l) => (!want.length || want.includes(l)) && fs.existsSync(path.join(srcDir, `${l}.lina`)))
        .sort();
    for (const leaf of leaves) {
        const loroPath = path.join(loroDir, `${leaf}.loro`);
        const h = PageHandle.load(new Uint8Array(fs.readFileSync(loroPath)));
        const card = JSON.parse(h.cardsJson()).find((c) => c.kind === 'code');
        if (!card) {
            console.error(`SKIP ${leaf}: its .loro has no code card`);
            process.exitCode = 1;
            continue;
        }
        const text = fileText(leaf);
        const splices = lineSplices(card.text, text);
        if (!splices.length) {
            console.log(`same  ${leaf}`);
            continue;
        }
        for (const sp of splices) h.spliceCard(card.id, sp.index, sp.del, sp.ins);
        h.commitAt(Date.now());
        if (h.source().replace(/\n+$/, '') !== text) {
            console.error(`FAILED ${leaf}: the baked source does not match ${ns}/${leaf}.lina`);
            process.exitCode = 1;
            continue;
        }
        const bytes = h.save();
        fs.writeFileSync(loroPath, bytes);
        console.log(`baked ${leaf}  ${splices.length} hunks  ${bytes.length} bytes`);
    }
} else if (verb === 'push') {
    const files = fs
        .readdirSync(srcDir)
        .filter((f) => f.endsWith('.lina'))
        .map((f) => f.slice(0, -'.lina'.length))
        .filter((l) => !want.length || want.includes(l))
        .sort();
    // Kits first, so a page that includes one finds it.
    files.sort((a, b) => Number(b.endsWith('-kit')) - Number(a.endsWith('-kit')) || a.localeCompare(b));
    await settled();
    for (const leaf of files) {
        const text = fileText(leaf);
        const out = await inPage(`
            ${openBody(`${ns}/${leaf}`)}
            const text = ${JSON.stringify(text)};
            const doc = __lit.doc;
            let card = JSON.parse(doc.page.cardsJson()).find((c) => c.kind === 'code');
            let made = false;
            if (!card) {
                const id = doc.addCard(48, 72, 820, 'code', '');
                card = { id, text: '' };
                made = true;
            }
            const splices = (${lineSplices.toString()})(card.text, text);
            let del = 0, ins = 0;
            for (const sp of splices) {
                doc.spliceCard(card.id, sp.index, sp.del, sp.ins);
                del += sp.del;
                ins += sp.ins.length;
            }
            if (splices.length || made) { doc.dirty(); doc.flush(); __lit.syncCards(); __lit.kick(); }
            return { made, del, ins, hunks: splices.length };
        `);
        console.log(`${out.made ? 'made ' : out.hunks ? 'edit ' : 'same '} ${leaf}  -${out.del} +${out.ins} chars in ${out.hunks} hunk${out.hunks === 1 ? '' : 's'}`);
    }
    // Read every page back. An edit that did not stick fails here, not
    // at the next pull.
    let bad = 0;
    for (const leaf of files) {
        const own = await inPage(`${openBody(`${ns}/${leaf}`)} return __lit.doc.source();`);
        if (own.replace(/\n+$/, '') !== fileText(leaf)) {
            console.error(`MISMATCH ${leaf}: the app page does not match ${ns}/${leaf}.lina after the push`);
            bad++;
        }
    }
    if (bad) process.exit(1);
    console.log(`verified ${files.length} pages`);
} else {
    fs.mkdirSync(loroDir, { recursive: true });
    fs.mkdirSync(srcDir, { recursive: true });
    const names = bridge
        ? (await issue('pages')).map((p) => p.name)
        : await inPage('return __lit.pages.map((p) => p.name)');
    const mine = names.filter((n) => n.toLowerCase().startsWith(`${ns}/`) && (!want.length || want.includes(leafOf(n))));
    if (!mine.length) {
        console.error(`nothing to pull: the app has no ${ns}/ pages`);
        process.exit(1);
    }
    for (const name of mine.sort()) {
        const r = bridge
            ? await issue('export', { page: name })
            : await inPage(`
                ${openBody(name)}
                if (${!keepSaves}) {
                    const saves = JSON.parse(__lit.doc.page.cardsJson()).filter((c) => c.kind === 'save');
                    for (const c of saves) __lit.doc.deleteCard(c.id);
                    if (saves.length) { __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards(); }
                }
                const bytes = __lit.doc.page.save();
                let bin = '';
                for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
                return { loro: btoa(bin), own: __lit.doc.source() };
            `);
        const leaf = leafOf(name);
        const bytes = Buffer.from(r.loro, 'base64');
        const loroPath = path.join(loroDir, `${leaf}.loro`);
        const srcPath = path.join(srcDir, `${leaf}.lina`);
        if (!force && fs.existsSync(srcPath) && fs.existsSync(loroPath)) {
            const unpushed = fileText(leaf) !== r.own.replace(/\n+$/, '') && fs.statSync(srcPath).mtimeMs > fs.statSync(loroPath).mtimeMs;
            if (unpushed) {
                console.error(`REFUSED ${leaf}: ${ns}/${leaf}.lina is newer than its .loro and differs from the app. Push it, or pull --force.`);
                process.exitCode = 1;
                continue;
            }
        }
        // A page whose source is the mirror's, and whose mirror nobody
        // has edited since its .loro was written, has nothing new. To
        // open a page adds a little to its document, so a .loro
        // written again would differ each time for no change.
        const ownText = r.own.endsWith('\n') ? r.own : `${r.own}\n`;
        const mirrorSame = fs.existsSync(srcPath) && fs.readFileSync(srcPath, 'utf8') === ownText;
        const settledPage =
            mirrorSame && fs.existsSync(loroPath) && fs.statSync(srcPath).mtimeMs <= fs.statSync(loroPath).mtimeMs + 2000;
        if (settledPage && !force) {
            console.log(`same  ${leaf}`);
            continue;
        }
        if (!mirrorSame) fs.writeFileSync(srcPath, ownText);
        fs.writeFileSync(loroPath, bytes);
        console.log(`wrote ${leaf}  ${bytes.length} bytes  ${r.own.split('\n').length} lines`);
    }
}
