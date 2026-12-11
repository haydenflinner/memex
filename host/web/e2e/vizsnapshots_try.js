// E2E verification for point-in-time per-line value snapshots and the
// evolution stepper inside live editor popovers (`.vizpin`).
//
// Drives the exact floating-heap linked list (`struct Node { val, next }`,
// 3 `push_front` calls + `reverse(head)` at Line 29):
//   1. Default popover anchored at Line 11 shows `[3]` (`L11 · 1/4`), NOT the
//      reversed end-of-cell value (`[3, 9, 42]`).
//   2. Clicking `▶` twice steps to Line 13 (`L13 · 3/4`), expanding `head.next`
//      to show `42 → 9 → 3`, highlighting Line 13 in CodeMirror, with zero code overlap.
//   3. Clicking `▶` once more steps to Line 29 (`L29 · 4/4`), showing `3 → 9 → 42`,
//      moving the leader curve & editor highlight to Line 29, with zero code overlap.
//   4. Pure unmutated variables show no stepper clutter (`stepCount === 1`).
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const SHOT_DIR = process.env.SHOT_DIR || '';
if (SHOT_DIR) mkdirSync(SHOT_DIR, { recursive: true });

const LINKED_LIST_SRC = [
    '// Floating-heap singly linked list',              // L1
    'struct Node {',                                    // L2
    '    val: int,',                                    // L3
    '    next: Node?,',                                 // L4
    '}',                                                // L5
    '',                                                 // L6
    'fn push_front(h: Node?, v: int) -> Node {',        // L7
    '    Node { val = v, next = h }',                   // L8
    '}',                                                // L9
    '',                                                 // L10
    'let head: Node? = push_front(null, 3);',           // L11
    'head = push_front(head, 9);',                      // L12
    'head = push_front(head, 42);',                     // L13
    '',                                                 // L14
    'fn reverse(h: Node?) -> Node? {',                  // L15
    '    let prev: Node? = null;',                      // L16
    '    let cur = h;',                                 // L17
    '    while let n = cur {',                          // L18
    '        let nx = n.next;',                         // L19
    '        n.next = prev;',                           // L20
    '        prev = n;',                                // L21
    '        cur = nx;',                                // L22
    '    }',                                            // L23
    '    return prev;',                                 // L24
    '}',                                                // L25
    '',                                                 // L26
    '// Reversing head down here:',                     // L27
    '',                                                 // L28
    'head = reverse(head);',                            // L29
].join('\n');

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const d = await Driver.launch();
const ev = (expr) => d.eval(expr, true);

async function saveShot(filename) {
    if (!SHOT_DIR) return;
    const { data } = await d.send('Page.captureScreenshot', { format: 'png' });
    const p = join(SHOT_DIR, filename);
    writeFileSync(p, Buffer.from(data, 'base64'));
    console.log(`  shot saved: ${p}`);
}

try {
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 1440,
        height: 900,
        deviceScaleFactor: 2,
        mobile: false,
    });
    await d.boot(BASE);
    await d.openPage('zz-vizsnapshots');

    const cardId = await ev(`(() => {
        const src = ${JSON.stringify(LINKED_LIST_SRC)};
        const id = __lit.doc.addCard(96, 120, 480, 'code', src);
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.setView(0, 0, 1.15);
        __lit.centerOn(540, 320);
        return id;
    })()`);

    await d.waitFor(`!!__lit.cmView('${cardId}')`, { timeout: 10000 });
    await ev(`__lit.kick()`);

    // Wait for `head` popover to appear with 4 point-in-time snapshots
    await d.waitFor(
        `(() => { const p = __lit.vizPinned.find((v) => v.name === 'head'); return !!p && p.stepCount === 4; })()`,
        { timeout: 20000, label: 'head popover with 4 snapshots' },
    );
    await d.frames(4);

    // 1. Verify Rule 1: default view is Line 11 (L11 · 1/4) showing [3], NOT reversed [3, 9, 42]
    const state0 = await ev(`(() => {
        const p = __lit.vizPinned.find((v) => v.name === 'head');
        const el = document.querySelector('.vizpin[data-viz-name="head"]');
        const pill = el?.querySelector('.vizstep-pill')?.textContent?.trim();
        const dots = el?.querySelectorAll('.vizstep-dot')?.length ?? 0;
        return {
            stepIdx: p?.stepIdx,
            stepCount: p?.stepCount,
            stepLine: p?.stepLine,
            stepInspect: p?.stepInspect,
            overlapping: p?.overlapping,
            pill,
            dots,
            brand: document.title,
        };
    })()`);
    console.log('  initial state:', JSON.stringify(state0));
    check('Rule 1 default: starts at L11 (stepIdx 0, 1/4)',
        state0.stepIdx === 0 && state0.stepCount === 4 && state0.stepLine === 11 && state0.pill === 'L11 · 1/4',
        JSON.stringify(state0));
    check('Rule 1 default: value at L11 is [3] (not reversed)',
        state0.stepInspect === 'Node { val: 3, next: null }',
        state0.stepInspect);
    check('Rule 1 default: 4 clickable step dots rendered', state0.dots === 4, `dots=${state0.dots}`);
    check('Rule 1 default: zero code overlap', state0.overlapping === false, `overlapping=${state0.overlapping}`);

    // 2. Step forward twice with real pointer clicks -> Line 13 (L13 · 3/4)
    await d.clickEl('.vizpin[data-viz-name="head"] .vizstep-btn[aria-label="Next snapshot"]');
    await d.waitFor(
        `__lit.vizPinned.find((v) => v.name === 'head')?.stepLine === 12`,
        { timeout: 5000, label: 'stepped to L12' },
    );
    await d.clickEl('.vizpin[data-viz-name="head"] .vizstep-btn[aria-label="Next snapshot"]');
    await d.waitFor(
        `__lit.vizPinned.find((v) => v.name === 'head')?.stepLine === 13`,
        { timeout: 5000, label: 'stepped to L13' },
    );
    await d.frames(3);

    // Expand `head.next` and `head.next.next` via real `.vizxp` clicks so the full 42 -> 9 -> 3 chain is drawn
    for (let k = 0; k < 2; k++) {
        const hasCollapsed = await ev(`!!document.querySelector('.vizpin[data-viz-name="head"] .vizxp:not(.vizxopen)')`);
        if (!hasCollapsed) break;
        const prevCount = await ev(`__lit.vizPinned.find((v) => v.name === 'head')?.specs?.length ?? 0`);
        await d.clickEl('.vizpin[data-viz-name="head"] .vizxp:not(.vizxopen)');
        await d.waitFor(
            `(__lit.vizPinned.find((v) => v.name === 'head')?.specs?.length ?? 0) > ${prevCount}`,
            { timeout: 10000, label: `expand node ${k + 1}` },
        );
        await d.frames(3);
    }

    const state13 = await ev(`(() => {
        const p = __lit.vizPinned.find((v) => v.name === 'head');
        const el = document.querySelector('.vizpin[data-viz-name="head"]');
        const pill = el?.querySelector('.vizstep-pill')?.textContent?.trim();
        const hiText = document.querySelector('.cm-vizline')?.textContent?.trim() ?? '';
        const texts = (p?.specs ?? []).filter((s) => s.kind === 'text').map((s) => ({ t: s.text, x: s.x }));
        return {
            stepIdx: p?.stepIdx,
            stepLine: p?.stepLine,
            stepInspect: p?.stepInspect,
            overlapping: p?.overlapping,
            leaderY0: p?.leader?.y0,
            pill,
            hiText,
            texts,
        };
    })()`);
    console.log('  L13 state:', JSON.stringify({ ...state13, texts: state13.texts.map((x) => x.t) }));
    const x42_13 = state13.texts.find((t) => t.t === '42')?.x ?? -1;
    const x9_13 = state13.texts.find((t) => t.t === '9')?.x ?? -1;
    const x3_13 = state13.texts.find((t) => t.t === '3')?.x ?? -1;
    check('L13 state: pill reads L13 · 3/4', state13.pill === 'L13 · 3/4', state13.pill);
    check('L13 state: inspect is 42 -> 9 -> 3',
        state13.stepInspect === 'Node { val: 42, next: Node { val: 9, next: Node { val: 3, next: null } } }',
        state13.stepInspect);
    check('L13 state: diagram draws 42 -> 9 -> 3 left-to-right',
        x42_13 >= 0 && x9_13 > x42_13 && x3_13 > x9_13,
        `x42=${x42_13}, x9=${x9_13}, x3=${x3_13}`);
    check('L13 state: editor highlights Line 13', state13.hiText.includes('push_front(head, 42)'), state13.hiText);
    check('L13 state: zero code overlap', state13.overlapping === false, `overlapping=${state13.overlapping}`);

    await d.frames(4);
    await saveShot('viz-snapshot-L13.png');

    // 3. Step forward once more -> Line 29 (L29 · 4/4) showing 3 -> 9 -> 42
    await d.clickEl('.vizpin[data-viz-name="head"] .vizstep-btn[aria-label="Next snapshot"]');
    await d.waitFor(
        `__lit.vizPinned.find((v) => v.name === 'head')?.stepLine === 29`,
        { timeout: 5000, label: 'stepped to L29' },
    );
    await d.frames(4);

    const state29 = await ev(`(() => {
        const p = __lit.vizPinned.find((v) => v.name === 'head');
        const el = document.querySelector('.vizpin[data-viz-name="head"]');
        const pill = el?.querySelector('.vizstep-pill')?.textContent?.trim();
        const hiText = document.querySelector('.cm-vizline')?.textContent?.trim() ?? '';
        const texts = (p?.specs ?? []).filter((s) => s.kind === 'text').map((s) => ({ t: s.text, x: s.x }));
        return {
            stepIdx: p?.stepIdx,
            stepLine: p?.stepLine,
            stepInspect: p?.stepInspect,
            overlapping: p?.overlapping,
            leaderY0: p?.leader?.y0,
            pill,
            hiText,
            texts,
        };
    })()`);
    console.log('  L29 state:', JSON.stringify({ ...state29, texts: state29.texts.map((x) => x.t) }));
    const x3_29 = state29.texts.find((t) => t.t === '3')?.x ?? -1;
    const x9_29 = state29.texts.find((t) => t.t === '9')?.x ?? -1;
    const x42_29 = state29.texts.find((t) => t.t === '42')?.x ?? -1;
    check('L29 state: pill reads L29 · 4/4', state29.pill === 'L29 · 4/4', state29.pill);
    check('L29 state: inspect is 3 -> 9 -> 42',
        state29.stepInspect === 'Node { val: 3, next: Node { val: 9, next: Node { val: 42, next: null } } }',
        state29.stepInspect);
    check('L29 state: diagram draws 3 -> 9 -> 42 left-to-right',
        x3_29 >= 0 && x9_29 > x3_29 && x42_29 > x9_29,
        `x3=${x3_29}, x9=${x9_29}, x42=${x42_29}`);
    check('L29 state: editor highlights Line 29', state29.hiText.includes('reverse(head)'), state29.hiText);
    check('L29 state: leader moved down from L13 to L29', state29.leaderY0 > state13.leaderY0 + 100, `y13=${state13.leaderY0}, y29=${state29.leaderY0}`);
    check('L29 state: zero code overlap', state29.overlapping === false, `overlapping=${state29.overlapping}`);

    await saveShot('viz-snapshot-L29.png');

    // 4. Verify pure unmutated variable has NO stepper clutter
    await d.openPage('zz-vizsnapshots-pure');
    const pureCard = await ev(`(() => {
        const id = __lit.doc.addCard(60, 72, 420, 'code', 'struct Pt { x: int, y: int }\\nlet p = Pt { x = 3, y = 4 };');
        __lit.doc.dirty();
        __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${pureCard}')`, { timeout: 10000 });
    await ev(`__lit.kick()`);
    await d.waitFor(`__lit.vizPinned.some((v) => v.name === 'p')`, { timeout: 15000, label: 'pure p popover' });
    const pureState = await ev(`(() => {
        const p = __lit.vizPinned.find((v) => v.name === 'p');
        const hasStepper = !!document.querySelector('.vizpin[data-viz-name="p"] .vizstep');
        return { stepCount: p?.stepCount, hasStepper };
    })()`);
    check('pure unmutated variable: single snapshot, zero stepper UI clutter',
        pureState.stepCount === 1 && pureState.hasStepper === false,
        JSON.stringify(pureState));
} finally {
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
