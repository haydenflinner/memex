/** The sphere-traced bird, `fields/sdf-bird`, in the browser.
 *
 *  (1) The page compiles and its checks pass. One check compares the
 *  compiled tracer with the tree walk, pixel for pixel, in this browser.
 *  (2) The large picture is not empty: the cardinal's red, the pale
 *  stand, and clear pixels around them. (3) The turntable shows the bird
 *  in each of its four views. (4) An edit to the sculpture repaints the
 *  picture with no reload: the cardinal becomes a blue jay. (5) An edit
 *  to the view repaints too, with no compile. (6) The phone column draws
 *  the picture inside the screen.
 *
 *  It also measures, and prints: the ms from an edit to the new picture,
 *  and where the ms go (compile, emit, load, rays) at several sizes.
 *  `--bench` prints the longer table for the devlog.
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/sdfbird_try.js
 */
// r[verify page.jit]
// r[verify page.jit.exact]
// r[verify page.jit.grid]
// r[verify page.jit.cache]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const BENCH = process.argv.includes('--bench');
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e, ms = 30000) => d.eval(e, true, ms);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];

/** In-page: counts over the canvas of the picture under `let name`.
 *  `red` is the cardinal's plumage, `blue` the jay's, `pale` the stand,
 *  `clear` a pixel with no ink. `quads` counts ink in each quarter, and
 *  `sum` changes when the picture does. */
const CENSUS = `(name) => {
    const c = document.querySelector('.vizbody[aria-label="' + name + ', a picture"] canvas');
    if (!c || !c.width) return null;
    const px = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
    const out = { w: c.width, h: c.height, red: 0, blue: 0, pale: 0, clear: 0, ink: 0, sum: 0, quads: [0, 0, 0, 0] };
    for (let y = 0; y < c.height; y++) for (let x = 0; x < c.width; x++) {
        const i = (y * c.width + x) * 4, r = px[i], g = px[i + 1], b = px[i + 2], a = px[i + 3];
        if (a < 8) { out.clear++; continue; }
        out.ink++;
        out.sum = (out.sum + r * 3 + g * 5 + b * 7 + (x ^ y)) % 1000000007;
        out.quads[(y * 2 >= c.height ? 2 : 0) + (x * 2 >= c.width ? 1 : 0)]++;
        if (a > 240 && r > 110 && g < 70 && b < 90) out.red++;
        if (a > 240 && b > 60 && b > r + 25 && b > g + 10) out.blue++;
        if (a > 240 && r > 170 && g > 160 && b > 140 && r - b < 60) out.pale++;
    }
    const box = c.getBoundingClientRect();
    out.left = box.left; out.right = box.right; out.screen = innerWidth;
    return out;
}`;
const census = (name) => ev(`JSON.stringify((${CENSUS})(${JSON.stringify(name)}))`).then(JSON.parse);

/** Replace `from` with `to` in the page's code, run the live pass, and
 *  answer the ms until the canvas of `name` shows other pixels. The
 *  clock starts before the splice and stops in the frame that finds the
 *  new picture. */
const editAndTime = (from, to, name, timeout = 60000) =>
    ev(`(async () => {
        const census = ${CENSUS};
        const before = census(${JSON.stringify(name)})?.sum;
        const card = __lit.cards.find((c) => c.kind === 'code' && c.text.includes(${JSON.stringify(from)}));
        if (!card) return -1;
        const t0 = performance.now();
        __lit.doc.spliceCard(card.id, card.text.indexOf(${JSON.stringify(from)}), ${from.length}, ${JSON.stringify(to)});
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        while (performance.now() - t0 < ${timeout}) {
            await new Promise((r) => requestAnimationFrame(r));
            const now = census(${JSON.stringify(name)})?.sum;
            if (now != null && now !== before) return performance.now() - t0;
        }
        return -2;
    })()`, timeout + 5000);

/** Run `tail` after the page's own program in the eval worker, and
 *  answer what `jit::cost()` read after it: the phases of the last jit
 *  call, in ms. The numbers leave the worker as the left sides of
 *  checks that fail on purpose. */
async function jitCost(tail) {
    const src = `${tail}\nlet cost__ = jit::cost()\n${[0, 1, 2, 3, 4].map((k) => `check cost__[${k}] < -1.0`).join('\n')}\n`;
    const rep = await ev(`__lit.evalClient.call('checks', [__lit.liveInfo.src + ${JSON.stringify('\n' + src)}], 120000)`, 130000).then(JSON.parse);
    if (rep.compileError) throw new Error(rep.compileError);
    const nums = rep.results.filter((r) => r.name.startsWith('cost__[')).map((r) => Number(/assertion failed: ([-0-9.e]+) </.exec(r.message)?.[1]));
    const [compile, emit, load, run, bytes] = nums;
    return { compile, emit, load, run, bytes };
}

try {
    await d.boot(BASE);

    // (1) the page, and the oracle check inside it
    await ev(`window.__birdPrev = __lit.report ?? null`);
    await d.openPage('fields/sdf-bird', { listed: true, timeout: 60000 });
    await ev(`__lit.runChecks()`);
    await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__birdPrev && ((r.results ?? []).length >= 2 || !!r.compileError); })()`, { timeout: 240000, label: 'sdf-bird checks' });
    const rep = await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, compileError: r.compileError ?? null, names: rs.map((x) => x.name), fails: rs.filter((x) => !x.ok).map((x) => x.name + ': ' + x.message) }; })()))`);
    check('fields/sdf-bird compiles', rep.compileError == null, rep.compileError);
    check('its checks pass', rep.count >= 2 && rep.fails.length === 0, JSON.stringify(rep));
    check('one check compares the compiled tracer with the tree walk', rep.names.some((n) => n.includes('fast_picture') && n.includes('== picture')), JSON.stringify(rep.names));

    // (2) the large picture
    await d.waitFor(`(() => { const c = (${CENSUS})('front'); return !!c && c.ink > 0; })()`, { timeout: 120000, label: 'front painted' });
    await sleep(500);
    const front = await census('front');
    const all = front.w * front.h;
    check('front: the bird and its stand fill 8% to 70% of the picture', front.ink > 0.08 * all && front.ink < 0.7 * all, JSON.stringify(front));
    check('front: the cardinal is red', front.red > 0.02 * all, JSON.stringify(front));
    check('front: the stand is pale', front.pale > 0.02 * all, JSON.stringify(front));
    check('front: rays that miss leave the page showing', front.clear > 0.3 * all, JSON.stringify(front));
    check('front: nothing is blue yet', front.blue < 0.002 * all, JSON.stringify(front));

    // (3) the turntable: a bird in each quarter
    const turn = await census('turn');
    check('turn: four views, each with a bird in it', !!turn && turn.quads.every((q) => q > 0.02 * (turn.w * turn.h) / 4) && turn.red > 0.01 * turn.w * turn.h, JSON.stringify(turn));

    // (4) the sculpting loop: an edit to the shape repaints, in place
    await ev(`window.__birdMark = 1`);
    const toJay = await editAndTime('let who = "cardinal"', 'let who = "bluejay"', 'front');
    await sleep(700);
    const jay = await census('front');
    check('edit: `who = "bluejay"` repaints the picture', toJay > 0, String(toJay));
    check('edit: the bird is now blue, not red', jay.blue > 0.01 * all && jay.red < 0.002 * all, JSON.stringify(jay));
    const jayTurn = await census('turn');
    check('edit: the turntable follows', !!jayTurn && jayTurn.blue > 0.005 * jayTurn.w * jayTurn.h && jayTurn.red < 0.002 * jayTurn.w * jayTurn.h, JSON.stringify(jayTurn));
    // and back, so that the phone opens the page as it ships
    const toCardinal = await editAndTime('let who = "bluejay"', 'let who = "cardinal"', 'front');
    await sleep(700);
    const back = await census('front');
    check('edit: `who = "cardinal"` brings the red back', toCardinal > 0 && back.red > 0.02 * all && back.blue < 0.002 * all, JSON.stringify(back));
    check('edit: the page did not reload', (await ev(`window.__birdMark`)) === 1);

    // the same loop, timed: five edits to the shape, each a new program
    const shapeMs = [];
    let turnDeg = '28.0';
    for (const next of ['31.0', '34.0', '37.0', '33.0', '28.0']) {
        const ms = await editAndTime(`blend(back, belly, 0.1), 2, ${turnDeg})`, `blend(back, belly, 0.1), 2, ${next})`, 'front');
        if (ms > 0) shapeMs.push(ms);
        turnDeg = next;
        await sleep(900);
    }
    check('edit: five edits to the shape each repaint', shapeMs.length === 5, JSON.stringify(shapeMs));
    console.log(`  shape edit to picture: ${shapeMs.map((m) => m.toFixed(0)).join(', ')} ms; median ${median(shapeMs).toFixed(0)} ms`);
    check('edit: a shape edit repaints in under 1.5 s', median(shapeMs) < 1500, String(median(shapeMs)));

    // (5) an edit to the view: the same program, new rays
    const viewMs = [];
    let yaw = '18.0';
    for (const next of ['40.0', '75.0', '120.0', '200.0', '18.0']) {
        const ms = await editAndTime(`shot(model, view(${yaw}, 10.0)`, `shot(model, view(${next}, 10.0)`, 'front');
        if (ms > 0) viewMs.push(ms);
        yaw = next;
        await sleep(900);
    }
    check('view: five edits to the yaw each repaint', viewMs.length === 5, JSON.stringify(viewMs));
    console.log(`  view edit to picture: ${viewMs.map((m) => m.toFixed(0)).join(', ')} ms; median ${median(viewMs).toFixed(0)} ms`);

    // where the ms go, at the shipped size. A species the page has not
    // drawn, so the program is new and nothing is cached.
    const fresh = await jitCost(`let pic__ = fast_picture(on_stand(bird("robin")), view(18.0, 10.0), 192)`);
    const again = await jitCost(`let pic__ = fast_picture(on_stand(bird("robin")), view(19.0, 10.0), 192)`);
    console.log(`  192²: compile ${fresh.compile.toFixed(1)} + emit ${fresh.emit.toFixed(1)} + load ${fresh.load.toFixed(1)} ms for a ${(fresh.bytes / 1000).toFixed(0)} KB module; rays ${fresh.run.toFixed(1)} ms first, ${again.run.toFixed(1)} ms warm`);
    check('cost: a new shape compiles, and a new view of it does not', fresh.compile > 0 && again.compile === 0 && again.run > 0, JSON.stringify({ fresh, again }));
    check('cost: 36,864 rays take under 1 s', again.run < 1000, JSON.stringify(again));

    if (BENCH) {
        // every op the eval worker runs for one shape edit, with its ms
        await ev(`(() => {
            const c = __lit.evalClient;
            window.__ops = [];
            if (!c.__timed) {
                const call = c.rpc.call.bind(c.rpc);
                c.rpc.call = (op, args, ...rest) => {
                    const t = performance.now();
                    const row = { op, at: t, ms: -1, out: 0 };
                    window.__ops.push(row);
                    return call(op, args, ...rest).then((v) => { row.ms = performance.now() - t; row.out = typeof v === 'string' ? v.length : 0; return v; });
                };
                c.__timed = true;
            }
        })()`);
        const t0 = await ev(`performance.now()`);
        const painted = await editAndTime('blend(back, belly, 0.1), 2, 28.0)', 'blend(back, belly, 0.1), 2, 30.0)', 'front');
        await sleep(2500);
        const ops = await ev(`JSON.stringify(window.__ops)`).then(JSON.parse);
        console.log(`  one shape edit: the picture changed after ${painted.toFixed(0)} ms; the worker ran:`);
        for (const o of ops) console.log(`    ${o.op.padEnd(10)} start +${(o.at - t0).toFixed(0).padStart(5)} ms, took ${o.ms.toFixed(0).padStart(5)} ms, answer ${(o.out / 1000).toFixed(0)} KB`);
        await editAndTime('blend(back, belly, 0.1), 2, 30.0)', 'blend(back, belly, 0.1), 2, 28.0)', 'front');
        await sleep(2500);

        // the live pass alone, called three ways on the page's program
        const timeOp = (op, srcExpr, extra) => ev(`(async () => { const src = ${srcExpr}; const t = performance.now(); const out = await __lit.evalClient.rpc.call(${JSON.stringify(op)}, [src${extra}], 120000); return [performance.now() - t, out.length]; })()`, 130000);
        const SRC = `__lit.liveInfo.src`;
        const fresh = (k) => `${SRC}.replace('2, 28.0)', '2, ${(28.5 + k * 0.25).toFixed(2)})')`;
        const noPics = `${SRC}.replace(/^let front = .*$/m, '').replace(/^let turn = .*$/m, '')`;
        const LIVE = `, '', false, true, null`;
        const rows = [];
        for (let k = 0; k < 3; k++) {
            const a = await timeOp('live', fresh(k), LIVE);
            const b = await timeOp('live', fresh(k), LIVE);
            const c = await timeOp('live', noPics, LIVE);
            rows.push([a, b, c]);
        }
        console.log('  the live pass (ms, answer KB): new shape | same again (pictures kept) | no pictures on the page');
        for (const [a, b, c] of rows) console.log(`    ${a[0].toFixed(0)} ms ${(a[1] / 1000).toFixed(0)} KB | ${b[0].toFixed(0)} ms ${(b[1] / 1000).toFixed(0)} KB | ${c[0].toFixed(0)} ms ${(c[1] / 1000).toFixed(0)} KB`);
        const noOracle = `${SRC}.replace(/^check fast_picture.*$/m, '')`;
        const ck = await timeOp('checks', SRC, '');
        const ck2 = await timeOp('checks', noOracle, '');
        console.log(`  the checks pass: ${ck[0].toFixed(0)} ms; without the tree-walk comparison: ${ck2[0].toFixed(0)} ms`);
        const MORE = '\nlet lens__ = [program(model).len() for _ in 0 .. 20]\n';
        const flatT = await timeOp('checks', `${SRC} + ${JSON.stringify(MORE)}`, '');
        console.log(`  the checks pass with 20 more calls of program(model): ${flatT[0].toFixed(0)} ms (${((flatT[0] - ck[0]) / 20).toFixed(1)} ms a call)`);

        // the rays alone, by size (the program is compiled by now)
        console.log('  size | rays ms (two views)');
        for (const n of [64, 96, 128, 192, 256, 384, 512]) {
            const a = await jitCost(`let pic__ = fast_picture(on_stand(bird("robin")), view(31.0, 10.0), ${n})`);
            const b = await jitCost(`let pic__ = fast_picture(on_stand(bird("robin")), view(211.0, 10.0), ${n})`);
            console.log(`  ${String(n).padStart(4)} | ${a.run.toFixed(1)}, ${b.run.toFixed(1)}`);
        }
        // edit to picture by size: the yaw changes and the size is `n`
        console.log('  size | view edit to picture ms (three edits)');
        let size = '192';
        for (const n of ['64', '128', '192', '256', '384', '512']) {
            await editAndTime(`), ${size}, 320.0px)`, `), ${n}, 320.0px)`, 'front');
            size = n;
            await sleep(900);
            const ms = [];
            let y = '18.0';
            for (const next of ['50.0', '140.0', '18.0']) {
                ms.push(await editAndTime(`shot(model, view(${y}, 10.0)`, `shot(model, view(${next}, 10.0)`, 'front'));
                y = next;
                await sleep(900);
            }
            console.log(`  ${n.padStart(4)} | ${ms.map((m) => m.toFixed(0)).join(', ')}`);
        }
        // an edit that makes no picture: what the page costs with no rays
        const idle = [];
        let k = '4';
        for (const next of ['5', '6', '4']) {
            idle.push(await editAndTime(`steepest(model, ${k})`, `steepest(model, ${next})`, 'none', 2500));
            k = next;
        }
        console.log(`  (an edit to a check, no new picture: waited ${idle.map((m) => m.toFixed(0)).join(', ')}; -2 is "no repaint", as it should be)`);
    }

    // (6) the phone column
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await d.navigate('about:blank');
    await d.boot(BASE, { bundle: true });
    await d.openPage('fields/sdf-bird', { listed: true, timeout: 60000 });
    await d.waitFor(`(() => { const c = (${CENSUS})('front'); return !!c && c.ink > 0; })()`, { timeout: 120000, label: 'phone: front painted' }).catch(() => {});
    const ph = await census('front');
    check('phone: the picture draws', !!ph && ph.ink > 0, JSON.stringify(ph));
    if (ph) {
        check('phone: the picture is inside the screen', ph.left >= 0 && ph.right <= ph.screen, JSON.stringify({ left: ph.left, right: ph.right, screen: ph.screen }));
        check('phone: it is the cardinal', ph.red > 0.02 * ph.w * ph.h, JSON.stringify(ph));
    }
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close();
    await closeVite?.();
}
console.log(ok ? 'sdfbird: all ok' : 'sdfbird: FAILED');
process.exit(ok ? 0 : 1);
