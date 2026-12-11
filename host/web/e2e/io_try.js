// The `io` ring in a real browser (spec game.io): a game card
// declares keyed asks per frame — two `io::wait` deadlines and an
// `io::fetch` — the host runs them off-VM (timers, fetch through the
// `visit.media` gate) and the replies ride `input.host.ios` back into
// the session, where the program reads body/kind itself. A
// private-network URL is refused with `ok` false, `error` naming the
// rule. r[verify game.io] r[verify game.io.fetch] r[verify game.io.wait]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
const waitFresh = async (base) => {
    for (let k = 0; k < 180; k++) {
        const h = await fetch(base + '__build-health').then((r) => r.json()).catch(() => null);
        if (h && !h.stale) return h;
        await new Promise((r) => setTimeout(r, 1000));
    }
    return null;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

// Three queued asks, two kinds: the waits fire host-side timers, the
// fetch is a `data:` URL — no network, not private, the own page's
// `visit.media` gate passes it. `bad` asks for loopback and expects a
// refusal. The program draws what the replies carry, so the canvas
// prims prove the round trip, not just the host-side maps.
const GAME = `struct W { t: s }
fn init() -> W { W { t = 0.0s } }
fn tick(w, _inp, _evs) -> W { w }
fn draw(w) {
    let a = io::wait("beat", 0.15);
    let b = io::wait("beat2", 0.3);
    let f = io::fetch("txt", "data:text/plain,hello%20io");
    let bad = io::fetch("bad", "http://127.0.0.1:1/x");
    if a != null { game::text(20.0px, 20.0px, "beat done", 15.0px, "#fff"); }
    if f != null { game::text(20.0px, 44.0px, f!.body, 15.0px, "#fff"); }
}
`;

try {
    check('the dev bundle is current', !!(await waitFresh(BASE)));
    await d.boot(BASE, { bundle: true });
    lap('booted');
    await d.openPage(`zz-ioring-${Date.now()}`, { timeout: 120000 });
    await ev(`(() => {
        const id = __lit.doc.addCard(48, 140, 1050, 'code', ${JSON.stringify(GAME)});
        for (const c of __lit.doc.cards()) if (c.id !== id && !c.text.trim()) __lit.doc.deleteCard(c.id);
        __lit.doc.dirty(); __lit.doc.flush();
    })()`);
    await ev(`(async () => { try { await __lit.simCall('gameStart', __lit.doc.page.source()); await __lit.simCall('gameStop'); return null } catch (e) { return String(e) } })()`)
        .then((cerr) => check('the io game compiles', !cerr, String(cerr)));
    await ev('__lit.game.start()');
    await d.waitFor('__lit.game.frames() > 3', { timeout: 20000, label: 'frames run' });

    // asks re-emit per frame but dedupe host-side: at most one in-flight
    // entry per key, ever
    const sessExpr = `__lit.game.io().find((s) => !s.auto)`;
    const inflight = await ev(`(${sessExpr} ?? {}).inflight ?? []`);
    check('queued asks dedupe to in-flight keys', new Set(inflight).size === inflight.length && inflight.length > 0 && inflight.length <= 4, JSON.stringify(inflight));

    // replies ride input.host.ios into the session — poll until the
    // two timers and the data: fetch all land
    await d.waitFor(`Object.keys((${sessExpr} ?? {}).replies ?? {}).length >= 4`, { timeout: 15000, label: 'all four replies delivered' });
    const replies = await ev(`(${sessExpr}).replies`);
    check('both waits reply ok', replies.beat?.ok === true && replies.beat2?.ok === true, JSON.stringify(replies));
    check('the data: fetch replies with its body', replies.txt?.ok === true && replies.txt?.body === 'hello io', JSON.stringify(replies.txt));
    check('loopback fetch refuses with a reason', replies.bad?.ok === false && replies.bad?.error === 'private-network', JSON.stringify(replies.bad));

    // the program read the delivered reply back inside the VM — the
    // body it drew is in this frame's prim stream
    const prims = await ev(`(__lit.game.rep() ?? {}).prims ?? []`);
    const texts = (prims ?? []).filter((p) => p.kind === 'text').map((p) => p.text ?? p.s ?? '');
    check('the program saw the wait reply', texts.includes('beat done'), JSON.stringify(texts));
    check('the program saw the fetch body', texts.includes('hello io'), JSON.stringify(texts));
} catch (e) {
    ok = false;
    console.log('  FAIL threw —', e);
} finally {
    await d.close().catch(() => {});
    closeVite();
}
console.log(ok ? 'io_try: all checks passed' : 'io_try: FAILURES above');
process.exitCode = ok ? 0 : 1;
