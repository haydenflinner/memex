// node test/vizsnapshots.test.ts
// Verifies pure-Lina point-in-time per-line snapshot capture & line-accurate lookup
// (`host/web/memex/vizsnapshots.lina`) against real `literate-wasm` `PageHandle`:
//   1. Exact floating-heap linked list (`struct Node { val: int, next: Node? }`,
//      3 `push_front` calls + `reverse(head)`): L11=[3], L12=[9,3], L13=[42,9,3], L29=[3,9,42]
//   2. Real `lessons/dsa-live-list.lina` (in-place `push_front(l, ...)` & `rpush_front`/`reverse(r)`)
//   3. In-place array & struct mutations (`xs.push`, `xs[0] = ...`, `p.x = ...`, alias mutation)
//   4. Pure unmutated variables: single snapshot, 0 extra prefix evals, no stepper clutter
//   5. No-op read-only statements (`print`, pure reads) deduplicated cleanly
//   6. Null-initialized variables synthesize clean fallback specs (`head → ∅`)
//   7. Collision-aware popover layout (`solvePopoverLayout`) remains overlap-free across steps
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import {
    scanTopStatements,
    planVarCheckpoints,
    maskSourceAfterStmt,
    collectVizSnapshots,
    snapshotAtLine,
    snapshotIndexAtLine,
    type VizSnapshot,
} from '../src/vizsnapshots.gen.ts';
import {
    solvePopoverLayout,
    popoverOverlapsCode,
    type CodeLineBox,
    type PopoverItem,
    type LayoutBounds,
} from '../src/popoverlayout.gen.ts';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
const ph = new PageHandle();

let passed = 0;
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    if (ok) {
        passed++;
    } else {
        failed++;
        console.error(`FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
};

function evalLive(src: string, expand: string[] | null = null): any {
    const exp = expand && expand.length ? JSON.stringify(expand) : null;
    return JSON.parse(ph.liveDrawsSource(src, '#1b1b1b', false, true, exp));
}

function listValsFromInspect(inspect: string): number[] {
    const out: number[] = [];
    for (const m of inspect.matchAll(/\bval:\s*(-?\d+)/g)) {
        out.push(Number(m[1]));
    }
    return out;
}

// ---------------------------------------------------------------------------
// 1. Exact floating-heap linked list: L11=[3], L12=[9,3], L13=[42,9,3], L29=[3,9,42]
// ---------------------------------------------------------------------------
{
    const src = [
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

    const stmts = scanTopStatements(src);
    check('linked-list: scans exact 4 top-level statements', stmts.length === 4, `got ${stmts.length}`);
    check('linked-list: statement lines are [11, 12, 13, 29]',
        stmts.map((s) => s.startLine).join(',') === '11,12,13,29',
        stmts.map((s) => s.startLine).join(','));

    // Masking after L13 preserves line count and fn reverse declaration
    const masked13 = maskSourceAfterStmt(src, stmts, 2);
    check('linked-list: mask preserves exact line count',
        masked13.split('\n').length === src.split('\n').length);
    check('linked-list: mask retains hoisted fn reverse declaration',
        masked13.includes('fn reverse(h: Node?)'));
    check('linked-list: mask blanks L29 reverse(head) call',
        !masked13.includes('head = reverse(head)'));

    const expand = ['head.next', 'head.next.next'];
    let prefixEvals = 0;
    const fin = evalLive(src, expand);
    const snapsByVar = collectVizSnapshots(src, fin, (s) => {
        prefixEvals++;
        return evalLive(s, expand);
    });

    const snaps: VizSnapshot[] = snapsByVar.head ?? [];
    check('linked-list: captures 4 distinct snapshots for head', snaps.length === 4, `got ${snaps.length}`);
    check('linked-list: runs only 3 intermediate prefix evals (reuses final pass)', prefixEvals === 3, `prefixEvals=${prefixEvals}`);
    check('linked-list: snapshot lines are [11, 12, 13, 29]',
        snaps.map((s) => s.line).join(',') === '11,12,13,29',
        snaps.map((s) => s.line).join(','));
    check('linked-list: stepIdx values are 0, 1, 2, 3',
        snaps.map((s) => s.stepIdx).join(',') === '0,1,2,3');

    check('linked-list: L11 has [3]',
        listValsFromInspect(snaps[0].inspect).join(',') === '3',
        snaps[0]?.inspect);
    check('linked-list: L12 has [9, 3]',
        listValsFromInspect(snaps[1].inspect).join(',') === '9,3',
        snaps[1]?.inspect);
    check('linked-list: L13 has [42, 9, 3]',
        listValsFromInspect(snaps[2].inspect).join(',') === '42,9,3',
        snaps[2]?.inspect);
    check('linked-list: L29 has [3, 9, 42]',
        listValsFromInspect(snaps[3].inspect).join(',') === '3,9,42',
        snaps[3]?.inspect);

    // Line-accurate lookup (Rule 1)
    check('linked-list: snapshotAtLine(11) -> [3]',
        listValsFromInspect(snapshotAtLine(snaps, 11)!.inspect).join(',') === '3');
    check('linked-list: snapshotAtLine(12) -> [9, 3]',
        listValsFromInspect(snapshotAtLine(snaps, 12)!.inspect).join(',') === '9,3');
    check('linked-list: snapshotAtLine(13) -> [42, 9, 3]',
        listValsFromInspect(snapshotAtLine(snaps, 13)!.inspect).join(',') === '42,9,3');
    check('linked-list: snapshotAtLine(20) (before reverse) -> [42, 9, 3]',
        listValsFromInspect(snapshotAtLine(snaps, 20)!.inspect).join(',') === '42,9,3');
    check('linked-list: snapshotAtLine(29) -> [3, 9, 42]',
        listValsFromInspect(snapshotAtLine(snaps, 29)!.inspect).join(',') === '3,9,42');
    check('linked-list: snapshotIndexAtLine(13) === 2, snapshotIndexAtLine(29) === 3',
        snapshotIndexAtLine(snaps, 13) === 2 && snapshotIndexAtLine(snaps, 29) === 3);

    // Verify rendered boxes-and-arrows diagram specs carry the right node values at L13 vs L29
    const texts13 = snaps[2].specs.filter((p) => p.kind === 'text').map((p) => p.text);
    const texts29 = snaps[3].specs.filter((p) => p.kind === 'text').map((p) => p.text);
    check('linked-list: L13 specs draw 42, 9, and 3',
        texts13.includes('42') && texts13.includes('9') && texts13.includes('3'),
        texts13.join(','));
    check('linked-list: L29 specs draw 3, 9, and 42',
        texts29.includes('3') && texts29.includes('9') && texts29.includes('42'),
        texts29.join(','));
    // Compare left-to-right X positions of node values 42 vs 3 at L13 vs L29
    const xOf = (specs: any[], label: string) => specs.find((p) => p.kind === 'text' && p.text === label)?.x ?? -1;
    check('linked-list: at L13, 42 is to the left of 3 (42 -> 9 -> 3)',
        xOf(snaps[2].specs, '42') < xOf(snaps[2].specs, '3'),
        `x42=${xOf(snaps[2].specs, '42')}, x3=${xOf(snaps[2].specs, '3')}`);
    check('linked-list: at L29, 3 is to the left of 42 (3 -> 9 -> 42)',
        xOf(snaps[3].specs, '3') < xOf(snaps[3].specs, '42'),
        `x3=${xOf(snaps[3].specs, '3')}, x42=${xOf(snaps[3].specs, '42')}`);
}

// ---------------------------------------------------------------------------
// 2. Real lesson `lessons/dsa-live-list.lina` (real heap reference nodes + reverse)
// ---------------------------------------------------------------------------
{
    const src = readFileSync(join(web, 'lessons/dsa-live-list.lina'), 'utf8');
    const fin = evalLive(src, ['head.next', 'head.next.next']);
    const snaps = collectVizSnapshots(src, fin, (s) => evalLive(s, ['head.next', 'head.next.next']));

    const headSnaps = snaps.head ?? [];
    check('dsa-live-list: head has 4 snapshots (L38, L39, L40, L43)',
        headSnaps.length === 4 && headSnaps.map((s) => s.line).join(',') === '38,39,40,43',
        headSnaps.map((s) => s.line).join(','));
    check('dsa-live-list: head evolves [3] -> [9,3] -> [5,9,3] -> [3,9,5]',
        listValsFromInspect(headSnaps[0].inspect).join(',') === '3' &&
        listValsFromInspect(headSnaps[1].inspect).join(',') === '9,3' &&
        listValsFromInspect(headSnaps[2].inspect).join(',') === '5,9,3' &&
        listValsFromInspect(headSnaps[3].inspect).join(',') === '3,9,5',
        headSnaps.map((s) => `[${listValsFromInspect(s.inspect).join(',')}]`).join(' -> '));
}

// ---------------------------------------------------------------------------
// 3. In-place array & struct mutation + alias mutation
// ---------------------------------------------------------------------------
{
    const src = [
        'let xs = [1, 2];',         // L1
        'xs.push(3);',              // L2
        'xs[0] = 99;',              // L3
        'struct Pt { x: int, y: int }', // L4
        'let p = Pt { x = 1, y = 2 };', // L5
        'p.x = 10;',                // L6
        'p.y += 5;',                // L7
        'let alias = p;',           // L8 (read-only alias binding; should NOT add duplicate snapshot)
        'alias.x = 42;',            // L9 (mutates p through alias!)
    ].join('\n');

    const fin = evalLive(src);
    const snaps = collectVizSnapshots(src, fin, (s) => evalLive(s));

    const xsSnaps = snaps.xs ?? [];
    check('in-place array: xs captures 3 snapshots at L1, L2, L3',
        xsSnaps.length === 3 && xsSnaps.map((s) => s.line).join(',') === '1,2,3',
        xsSnaps.map((s) => `${s.line}:${s.inspect}`).join(' | '));
    check('in-place array: xs values evolve [1, 2] -> [1, 2, 3] -> [99, 2, 3]',
        xsSnaps[0].inspect === '[1, 2]' && xsSnaps[1].inspect === '[1, 2, 3]' && xsSnaps[2].inspect === '[99, 2, 3]',
        xsSnaps.map((s) => s.inspect).join(' -> '));

    const pSnaps = snaps.p ?? [];
    check('in-place struct + alias: p captures 4 snapshots at L5, L6, L7, L9 (skipping L8 alias bind)',
        pSnaps.length === 4 && pSnaps.map((s) => s.line).join(',') === '5,6,7,9',
        pSnaps.map((s) => `${s.line}:${s.inspect}`).join(' | '));
    check('in-place struct + alias: p values evolve (1,2) -> (10,2) -> (10,7) -> (42,7)',
        pSnaps[0].inspect === 'Pt { x: 1, y: 2 }' &&
        pSnaps[1].inspect === 'Pt { x: 10, y: 2 }' &&
        pSnaps[2].inspect === 'Pt { x: 10, y: 7 }' &&
        pSnaps[3].inspect === 'Pt { x: 42, y: 7 }',
        pSnaps.map((s) => s.inspect).join(' -> '));
}

// ---------------------------------------------------------------------------
// 4. Pure unmutated variables: single snapshot, 0 extra prefix evals, no clutter
// ---------------------------------------------------------------------------
{
    const src = [
        'struct Box { val: int }',
        'let origin = Box { val = 7 };',
        'let doubled = origin.val * 2;',
        'print(origin);',
    ].join('\n');

    const fin = evalLive(src);
    const plan = planVarCheckpoints(src, Object.keys(fin.envDraw));
    check('pure unmutated: multiNames is empty', plan.multiNames.length === 0, JSON.stringify(plan.multiNames));
    check('pure unmutated: evalStmtIndices is empty', plan.evalStmtIndices.length === 0);

    let extraEvals = 0;
    const snaps = collectVizSnapshots(src, fin, (s) => {
        extraEvals++;
        return evalLive(s);
    });
    check('pure unmutated: performs 0 extra prefix evals', extraEvals === 0, `extraEvals=${extraEvals}`);
    check('pure unmutated: origin has exactly 1 snapshot at L2 (no stepper)',
        snaps.origin?.length === 1 && snaps.origin[0].line === 2 && snaps.origin[0].inspect === 'Box { val: 7 }',
        JSON.stringify(snaps.origin));
}

// ---------------------------------------------------------------------------
// 5. No-op reads / print lines do not create duplicate snapshots
// ---------------------------------------------------------------------------
{
    const src = [
        'struct Counter { n: int }',
        'let c = Counter { n = 1 };',
        'print(c);',
        'let peek = c.n + 0;',
        'c.n = 2;',
        'print(c);',
    ].join('\n');

    const fin = evalLive(src);
    const snaps = collectVizSnapshots(src, fin, (s) => evalLive(s));
    check('dedup: c has exactly 2 snapshots (L2 and L5, skipping print/peek)',
        snaps.c?.length === 2 && snaps.c.map((s) => s.line).join(',') === '2,5',
        snaps.c?.map((s) => `${s.line}:${s.inspect}`).join(' | '));
}

// ---------------------------------------------------------------------------
// 6. Null-initialized variable synthesizes clean fallback specs (`head → ∅`)
// ---------------------------------------------------------------------------
{
    const src = [
        'struct Node { val: int, next: Node? }',
        'let head: Node? = null;',
        'head = Node { val = 5, next = null };',
    ].join('\n');

    const fin = evalLive(src);
    const snaps = collectVizSnapshots(src, fin, (s) => evalLive(s));
    check('null-init: head has 2 snapshots at L2 and L3',
        snaps.head?.length === 2 && snaps.head.map((s) => s.line).join(',') === '2,3',
        snaps.head?.map((s) => `${s.line}:${s.inspect}`).join(' | '));
    check('null-init: L2 snapshot synthesizes non-empty fallback specs containing ∅',
        snaps.head[0].inspect === 'null' &&
        snaps.head[0].specs.length > 0 &&
        snaps.head[0].specs.some((p) => p.kind === 'text' && p.text === '∅'),
        JSON.stringify(snaps.head[0].specs));
    check('null-init: L3 snapshot renders real Node box',
        snaps.head[1].inspect === 'Node { val: 5, next: null }' &&
        snaps.head[1].specs.some((p) => p.kind === 'text' && p.text === '5'));
}

// ---------------------------------------------------------------------------
// 7. Collision-aware layout preservation across stepped popover positions
// ---------------------------------------------------------------------------
{
    const codeLines: CodeLineBox[] = [];
    for (let i = 0; i < 29; i++) {
        const w = i === 12 ? 240 : i === 28 ? 190 : 320;
        codeLines.push({ x0: 64, y0: 200 + i * 20, x1: 64 + w, y1: 200 + i * 20 + 19 });
    }
    const bounds: LayoutBounds = { minX: 12, maxX: 1400, codeGap: 24, stackGap: 14, bandPadY: 8 };

    // Step at L13 (index 12) and step at L29 (index 28), with stepper header width accounted for
    const itemL13: PopoverItem = {
        id: 'head',
        anchorX: 64 + 240,
        anchorY: 200 + 12 * 20 + 10,
        anchorTop: 200 + 12 * 20,
        width: 340,
        height: 112,
        cardX: 48,
        cardRight: 520,
        userDx: 0,
        userDy: 0,
    };
    const [pl13] = solvePopoverLayout([itemL13], codeLines, bounds);
    check('layout L13: zero code overlap and visible leader pointing to L13',
        !pl13.overlapping && !popoverOverlapsCode(pl13.x, pl13.y, pl13.width, pl13.height, codeLines, 2) &&
        pl13.leader.show && Math.abs(pl13.leader.y0 - itemL13.anchorY) < 0.1);

    const itemL29: PopoverItem = {
        ...itemL13,
        anchorX: 64 + 190,
        anchorY: 200 + 28 * 20 + 10,
        anchorTop: 200 + 28 * 20,
    };
    const [pl29] = solvePopoverLayout([itemL29], codeLines, bounds);
    check('layout L29: zero code overlap and leader glides down to L29',
        !pl29.overlapping && !popoverOverlapsCode(pl29.x, pl29.y, pl29.width, pl29.height, codeLines, 2) &&
        pl29.leader.show && pl29.y > pl13.y && Math.abs(pl29.leader.y0 - itemL29.anchorY) < 0.1);
}

console.log(`vizsnapshots.test.ts: ${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
