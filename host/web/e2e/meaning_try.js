// The meaning palette in the app: a Z-set's removed rows take the sign
// color by default, and the four-color setting adds the added weights,
// the axis glyphs and the identity tints. Both themes.
//
//   ../../tools/build-lock node e2e/meaning_try.js
//   MEANING_SHOTS=/some/dir … also writes light/dark × quiet/four PNGs
//
// A document page holds two baskets and their change (a Z-set with a
// removed row); its `let`s show as HTML tables. A code page holds
// axis-tagged quantities, a printed Z-set (pinned open) and the
// from-rust doubly linked list. The checks read computed colors, so
// they hold whatever the screenshots look like.
//
// r[verify app.meaning.default]
// r[verify app.meaning.setting]
// r[verify app.meaning.sign.table]
// r[verify app.meaning.pills]
// r[verify app.meaning.axis]
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { MEANING } from '../src/meaning.ts';

const SHOTS = process.env.MEANING_SHOTS || null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const rgb = (hex) => `rgb(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(', ')})`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const DOC_SRC = `use std::polars::*;
let old_basket = table { item, n
    "apple", 2
    "bread", 1
    "milk", 1
}
let new_basket = table { item, n
    "apple", 2
    "fig", 3
    "milk", 1
}
let change = changes(query z { new_basket }, query z { old_basket })`;

const CODE_SRC = `use std::polars::*;
let basket = query z { table { item, w
    "apple", 1
    "bread", -1
    "fig", 2
} }
print(basket)
let speed: px↔ = 3.0px
let lift = 50.0px↑
let depth = 2.0px⊙
struct Node { val: int, prev: Node?, next: Node? }
struct List { head: Node?, tail: Node?, len: int }
fn empty() -> List { List { head = null, tail = null, len = 0 } }
fn push_back(l: List, v: int) -> Node {
    let n = Node { val = v, prev = l.tail, next = null }
    if let t? = l.tail { t.next = n } else { l.head = n }
    l.tail = n
    l.len += 1
    n
}
let l = empty()
let a = push_back(l, 1)
let b = push_back(l, 2)
let c = push_back(l, 3)
print(l)`;

async function plant(name, src, paged) {
    await d.openPage(name, { timeout: 90000 });
    await ev(`(async () => {
        for (const c of __lit.cards) __lit.doc.deleteCard(c.id);
        ${paged ? "__lit.doc.addCard(20, 20, 900, 'container', '¶paged');" : ''}
        __lit.doc.addCard(40, 40, 860, 'code', ${JSON.stringify(src)});
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        return 0;
    })()`);
}

async function shot(label) {
    if (!SHOTS) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(join(SHOTS, `${label}.png`), Buffer.from(s.data, 'base64'));
}

async function setMode(theme, meaning) {
    await ev(`(async () => {
        if (__lit.theme !== ${JSON.stringify(theme)}) __lit.theme = ${JSON.stringify(theme)};
        if (__lit.meaning !== ${JSON.stringify(meaning)}) __lit.toggleMeaning();
        await new Promise((r) => setTimeout(r, 400));
        return 0;
    })()`);
}

const colorOf = (sel) => ev(`(() => { const e = document.querySelector(${JSON.stringify(sel)}); return e ? getComputedStyle(e).color : null; })()`);

try {
    await d.navigate(BASE);
    await d.waitForApp();
    await d.waitForBundle();

    // ---- the document page: Z-set tables -------------------------------
    await plant('zz-meaning-doc', DOC_SRC, true);
    await d.waitFor(`document.querySelectorAll('table.outtable').length >= 3`, { timeout: 60000, label: 'doc tables' });
    for (const theme of ['light', 'dark'])
        for (const meaning of ['quiet', 'four']) {
            await setMode(theme, meaning);
            const neg = await colorOf('tr.mp-neg td');
            check(`${theme}/${meaning}: removed row in sign color`, neg === rgb(MEANING.sign.neg[theme]), neg);
            const pos = await colorOf('td.wcell.mp-pos');
            const want = meaning === 'four' ? rgb(MEANING.sign.pos[theme]) : null;
            check(
                `${theme}/${meaning}: added weight ${meaning === 'four' ? 'in' : 'not in'} added color`,
                meaning === 'four' ? pos === want : pos !== rgb(MEANING.sign.pos[theme]),
                pos,
            );
            await shot(`zset-${theme}-${meaning}`);
        }
    const negText = await ev(`(() => [...document.querySelectorAll('tr.mp-neg td')].map((t) => t.textContent).join(' '))()`);
    check('the removed row still says -1', /-1/.test(negText), negText);

    // ---- the code page: axes, a printed frame, the list ----------------
    await setMode('light', 'quiet');
    await plant('zz-meaning-code', CODE_SRC, false);
    await d.waitFor(`document.querySelectorAll('.cm-printval').length >= 2`, { timeout: 60000, label: 'chips' });
    // pin the printed frame open; a theme flip re-runs the page, and a
    // fresh run closes the pin, so pin again after each mode change
    const pinFrame = async () => {
        await sleep(800);
        await ev(`(() => { if (document.querySelector('.cm-pinblock-out')) return 0; const c = [...document.querySelectorAll('.cm-printval')].find((e) => /shape/.test(e.textContent)); c?.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); return 0; })()`);
        await d.waitFor(`!!document.querySelector('.cm-pinblock-out .mp-neg')`, { timeout: 10000, label: 'pinned frame' });
    };
    for (const theme of ['light', 'dark'])
        for (const meaning of ['quiet', 'four']) {
            await setMode(theme, meaning);
            await pinFrame();
            // the pinned log is dark in both themes, so it takes dark tokens
            const pinNeg = await colorOf('.cm-pinblock-out .mp-neg');
            check(`${theme}/${meaning}: pinned removed row in sign color`, pinNeg === rgb(MEANING.sign.neg.dark), pinNeg);
            const ax = await colorOf('.cm-content .mp-ax-y');
            check(
                `${theme}/${meaning}: ↑ in code ${meaning === 'four' ? 'takes' : 'does not take'} the y color`,
                meaning === 'four' ? ax === rgb(MEANING.axis.y[theme]) : ax !== rgb(MEANING.axis.y[theme]),
                ax,
            );
            const axz = await colorOf('.cm-content .mp-ax-z');
            check(`${theme}/${meaning}: ⊙ marked as z`, axz !== null);
            await shot(`code-${theme}-${meaning}`);
        }
    // the list: fresh wasm prints `Node 1 ↺`; an older module `Node #1 ↺`
    const listChip = await ev(`(() => [...document.querySelectorAll('.cm-printval')].map((e) => e.textContent).find((t) => /^\\s*→ List/.test(t)) ?? '')()`);
    if (/Node \d+ ↺/.test(listChip)) {
        const ids = await ev(`(() => [...document.querySelectorAll('.cm-printval [class*="mp-id-"]')].map((e) => e.className + ':' + e.textContent))()`);
        check('identity: each back-reference tinted with its node', ids.length >= 6, JSON.stringify(ids));
    } else console.log(`  skip identity: the wasm module prints ${JSON.stringify(listChip.trim().slice(0, 60))} (older than mimas 66c8921)`);
    // the setting is the viewer's, kept on the device
    await setMode('light', 'four');
    check('setting stored per viewer', (await ev(`localStorage.getItem('literate:meaning')`)) === 'four');
    await setMode('light', 'quiet');
    check('setting off stored', (await ev(`localStorage.getItem('literate:meaning')`)) === 'quiet');
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'meaning_try: ok' : 'meaning_try: FAIL');
process.exit(ok ? 0 : 1);
