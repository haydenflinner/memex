// `use "img"` takes the shipped kit over a mirror of someone's stub page
// named `img`. alice owns a page named `img` that holds only `fn square`.
// She shares it with bob, and bob's replica files the mirror home under its
// bare name, `img`. Before the fix bob's `use "img"` read that stub, and
// every drawing card lost the `Img` enum. Now bob gets `parts/img` and a
// status line that names both. alice's own `img` page still answers her
// own `use "img"`, with a line that says it hides the kit.
//
// r[verify include.kit-first] r[verify include.kit-shadow]
//
//     node e2e/use_kit_first_try.js
import { elapse } from './drive.js';
import { startNet } from './livenet.js';
import { acceptSent } from './sent.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const N = (expr) => `__lit.network()${expr}`;
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const js = JSON.stringify;
const addCard = (d, text, y = 40) => d.eval(`__lit.doc.addCard(40, ${y}, 400, 'code', ${js(text)}); __lit.syncCards()`, true);
const source = (d, name) => d.eval(`__lit.fetchPageSource(${js(name)}).then((s) => s ?? '')`, true);

try {
    for (const d of [A, B]) await d.boot(net.url);
    for (const d of [A, B]) await until(d, N('.connected'), 'linked to the host', 120000);
    for (const [d, name] of [[A, 'alicek'], [B, 'bobk']]) {
        await d.eval(N(`.create(${js(name)})`), true);
        const err = await d.eval(N(`.claim(${js(name)})`), true);
        if (err) throw new Error(`claim ${name}: ${err}`);
    }

    // alice's stub: a page named `img` with one helper and no Img enum
    // (opening `img` by name would land on the shipped parts/img through
    // the suffix rule, so the stub is made under another name and renamed)
    await A.openPage('img-stub');
    await addCard(A, 'fn square(n: int) -> int { n * n }');
    await A.eval(`__lit.openPage("=img")`, true);
    await until(A, `__lit.doc.name() === 'img'`, 'the stub is named img');
    const aLocal = await A.eval('__lit.doc.id');
    await until(A, `!!${N(`.rosterOf(${js(aLocal)})`)}`, 'the stub gets a roster', 60000);
    await A.eval(N(`.share('@bobk', 'write')`), true);
    await acceptSent(B, { name: 'img' });
    await until(B, `__lit.pages.some((p) => p.name === 'img' && p.id.startsWith('library-'))`, 'the share reaches bob', 90000);
    const mirror = await B.eval(`__lit.pages.find((p) => p.name === 'img' && p.id.startsWith('library-')).id`);
    for (let i = 0; i < 10; i++) {
        if (await B.eval(`__lit.doc && __lit.doc.id === ${js(mirror)}`, true)) break;
        await B.eval(`__lit.openPageId(${js(mirror)})`, true);
        await elapse(3000, 'the mirror fills');
    }
    await until(B, `__lit.cards.some((c) => c.text.includes('fn square'))`, 'bob reads the mirror', 90000);
    ok('bob holds a mirror named img', mirror.startsWith('library-'), mirror);

    // bob's own page: `use "img"` must reach the shipped kit
    await B.openPage('kit-first');
    const bsrc = await source(B, 'img');
    ok('bob\'s use "img" reads the shipped kit', /enum Img\b/.test(bsrc), bsrc.slice(0, 160));
    ok('…not alice\'s stub', !/fn square\(n: int\)/.test(bsrc));
    const bstatus = await B.eval('__lit.status');
    ok('…and the status line names the kit and the mirror', /parts\/img/.test(bstatus) && bstatus.includes(mirror), bstatus);
    await addCard(B, 'use "img";\n\nlet pic = [Img::Rect { x = 10.0px, y = 10.0px, w = 40.0px, h = 20.0px, fill = "#264653", stroke = "", stroke_w = 0.0px }]\ncheck pic.len() == 1');
    await elapse(4000, 'bob\'s page compiles');
    const berr = await B.eval('__lit.compileError ?? ""');
    ok('bob\'s drawing card compiles', !berr, String(berr).slice(0, 300));

    // alice's own `img` page still answers her own use, with a warning
    await A.openPage('alice-draws');
    const asrc = await source(A, 'img');
    ok('alice\'s own img page answers her use', /fn square\(n: int\)/.test(asrc), asrc.slice(0, 160));
    const astatus = await A.eval('__lit.status');
    ok('…and the status line says it hides the kit', /hides the shipped parts\/img/.test(astatus), astatus);
} catch (e) {
    results.push(`FAIL threw — ${e instanceof Error ? e.message : e}`);
} finally {
    for (const r of results) console.log(r);
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    await net.stop();
    process.exit(fails ? 1 : 0);
}
