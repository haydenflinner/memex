// card_flow.js — 📐/card-flow, the shared e2e. Flowed cards never overlap.
//
//   node host/web/e2e/card_flow.js --thin <port> [--browser <port>]
//
// Thin half (devon): on a scratch page, 50 mixed-length positionless
// inserts leave zero overlapping card rects, and `relayout` repairs a
// page stacked the old way (40 + 24·n, 170 tall) with reading order
// kept. Browser half (moose): the same 50 inserts through a browser
// bridge, and growing one card by 300 units moves every flowed card
// below it by 300 and nothing else. Each half runs when its port is given.
//
// The thin must run a build with `flow.rs` (423eada0's successor); a
// frozen body without it fails the first assertion, which is the point.
// A bridge with no person gets a scratch one (`self become flow-e2e`);
// the scratch page is named `card-flow-e2e-<time>` and is left behind.
//
// r[verify page.insert.flow]
// r[verify page.insert.relayout]

import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';
const args = process.argv.slice(2);
const opt = (k) => {
    const i = args.indexOf(k);
    return i >= 0 ? args[i + 1] : undefined;
};
const thin = opt('--thin');
const browser = opt('--browser');
if (!thin && !browser) {
    console.error('usage: card_flow.js --thin <port> [--browser <port>]');
    process.exit(2);
}

async function issue(port, op, a) {
    const r = await fetch(`http://127.0.0.1:${port}/agent/issue`, {
        method: 'POST',
        headers: bridgeHeaders(port),
        body: JSON.stringify({ op, args: a }),
    });
    const d = await r.json();
    if (!d.ok) throw new Error(`${op}: ${d.error ?? JSON.stringify(d)}`);
    return d.result;
}

/// The 50-card mix: short and long markdown, code, prose, a data table.
function mixed(i) {
    switch (i % 5) {
        case 0:
            return ['md', `## card ${i}\n\nshort.`];
        case 1:
            return ['md', `## card ${i}\n\n${'a long paragraph that wraps. '.repeat(20 + i)}`];
        case 2:
            return ['code', Array.from({ length: 3 + (i % 17) }, (_, k) => `let v${k} = ${k}`).join('\n')];
        case 3:
            return ['prose', `= heading ${i}\n\n${'prose text '.repeat(30)}`];
        default:
            return ['data', `t\nname\tn\n${Array.from({ length: i % 20 }, (_, k) => `r${k}\t${k}`).join('\n')}`];
    }
}

/// Visible card pairs whose rects overlap (touching does not count).
function overlaps(cards) {
    const v = cards.filter((c) => !c.hidden && c.kind !== 'eye');
    const out = [];
    for (let i = 0; i < v.length; i++)
        for (let j = i + 1; j < v.length; j++) {
            const a = v[i],
                b = v[j];
            if (a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h) out.push([a.id, b.id]);
        }
    return out;
}

let failed = 0;
const pass = (ok, line) => {
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${line}`);
    if (!ok) failed++;
};

async function thinHalf(port) {
    const me = await issue(port, 'self', { op: 'status' });
    if (!me.person) await issue(port, 'self', { op: 'become', name: 'flow-e2e' });
    const stamp = Date.now();
    // 1. fifty positionless inserts
    const flow = await issue(port, 'goto', { page: `card-flow-e2e-${stamp}`, create: true });
    const page = flow.roster;
    for (const c of (await issue(port, 'readpage', { page })).cards) await issue(port, 'delete', { page, card: c.id });
    for (let i = 0; i < 50; i++) {
        const [kind, text] = mixed(i);
        await issue(port, 'insert', { page, kind, text });
    }
    const cards = (await issue(port, 'readpage', { page })).cards;
    const bad = overlaps(cards);
    pass(cards.length === 50 && bad.length === 0, `thin: 50 mixed inserts, ${cards.length} cards, ${bad.length} overlapping pairs`);

    // 2. a page stacked the old way, then `relayout`
    const old = await issue(port, 'goto', { page: `card-flow-e2e-${stamp}-old`, create: true });
    const op = old.roster;
    for (const c of (await issue(port, 'readpage', { page: op })).cards) await issue(port, 'delete', { page: op, card: c.id });
    const ids = [];
    for (let i = 0; i < 20; i++) {
        const [kind, text] = mixed(i);
        ids.push((await issue(port, 'insert', { page: op, kind, text, x: 60, y: 40 + 24 * i })).id);
    }
    const before = overlaps((await issue(port, 'readpage', { page: op })).cards).length;
    const r = await issue(port, 'relayout', { page: op });
    const after = (await issue(port, 'readpage', { page: op })).cards;
    const order = [...after].sort((a, b) => a.y - b.y).map((c) => c.id);
    pass(
        before > 0 && overlaps(after).length === 0 && r.overlaps_after === 0 && order.join() === ids.join(),
        `thin: relayout of a 24-unit stack, overlaps ${before} -> ${overlaps(after).length}, moved ${r.moved}, order kept ${order.join() === ids.join()}`,
    );
}

// r[verify page.flow.root] · r[verify page.flow.heights]
/// Read the open page until its rects hold still for two seconds: the
/// browser's reflow runs on animation frames and resize events, and a
/// prose card's height lands when its typeset pass finishes, a beat or
/// several after an op.
async function settled(port, page) {
    let last = '';
    let still = 0;
    for (let i = 0; i < 80; i++) {
        await new Promise((r) => setTimeout(r, 250));
        const cards = (await issue(port, 'readpage', { page })).cards;
        const sig = JSON.stringify(cards.map((c) => [c.id, c.x, c.y, c.w, c.h]));
        still = sig === last ? still + 1 : 0;
        if (still >= 8) return cards;
        last = sig;
    }
    return (await issue(port, 'readpage', { page })).cards;
}

async function browserHalf(port) {
    // moose: the same 50 inserts through the browser bridge, then grow
    // one flowed card by 300 and assert only the cards below move by 300.
    const me = await issue(port, 'self', { op: 'status' });
    if (!me.person) await issue(port, 'self', { op: 'become', name: 'flow-e2e' });
    const page = `card-flow-e2e-browser-${Date.now()}`;
    await issue(port, 'goto', { page, create: true });
    for (const c of (await issue(port, 'readpage', { page })).cards) await issue(port, 'delete', { page, card: c.id });
    // card 25 is a fixed-height frame, so the grow step can add exactly 300
    let frameId = '';
    for (let i = 0; i < 50; i++) {
        const [kind, text] = i === 25 ? ['frame', ''] : mixed(i);
        const r = await issue(port, 'insert', { page, kind, text });
        if (i === 25) {
            frameId = r.id;
            // a frame stores h 0 and shows an estimate; pin it, so the
            // stored height is the one on screen and +300 is a growth
            await issue(port, 'move', { page, card: frameId, h: 400 });
        }
    }
    const cards = await settled(port, page);
    const bad = overlaps(cards);
    pass(cards.length === 50 && bad.length === 0, `browser: 50 mixed inserts, ${cards.length} cards, ${bad.length} overlapping pairs`);

    // grow the frame by 300: the cards below it in its column move by
    // exactly 300, every other card stays where it was
    const f = cards.find((c) => c.id === frameId);
    await issue(port, 'move', { page, card: frameId, h: f.h + 300 });
    const after = await settled(port, page);
    const at = new Map(after.map((c) => [c.id, c]));
    const below = (c) => c.id !== f.id && c.y >= f.y + f.h - 0.5 && c.x < f.x + f.w && f.x < c.x + c.w;
    let wrong = [];
    for (const c of cards) {
        const now = at.get(c.id);
        if (!now) { wrong.push(`${c.id} gone`); continue; }
        const want = below(c) ? c.y + 300 : c.y;
        if (Math.abs(now.y - want) > 0.5) wrong.push(`${c.id.slice(0, 8)} y ${c.y}->${now.y}, want ${want}`);
    }
    const nBelow = cards.filter(below).length;
    pass(
        at.get(frameId).h === f.h + 300 && nBelow > 0 && wrong.length === 0 && overlaps(after).length === 0,
        `browser: grow one card by 300, ${nBelow} cards below moved by 300, ${wrong.length} wrong${wrong.length ? ': ' + wrong.slice(0, 3).join('; ') : ''}, ${overlaps(after).length} overlaps`,
    );
}

try {
    if (thin) await thinHalf(thin);
    if (browser) await browserHalf(browser);
} catch (e) {
    pass(false, String(e.message ?? e));
}
process.exit(failed ? 1 : 0);
