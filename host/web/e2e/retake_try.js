// Retakes and tape extension on a finished taped lesson, against a live
// session (node e2e/live.js --port 7411; see .claude/skills/app-live):
//
//     node e2e/retake_try.js dcic-4-flag
//
// Pauses the stage at chunk 6 in cut mode, edits the first card there,
// plays: the edit must fold in as a retake chunk at 6, the cut's later
// directions shift by one, the origin page takes the same ops, the film
// shows the fix before the stop and every later chunk still lands. Then
// a direct edit on the page and "page tape" must extend the one tape
// card with the cut kept, and the replica must not show its own pedal.
// Leaves the lesson page changed. Re-author it afterwards.
//
// r[verify edittape.retake] r[verify edittape.extend]
const BASE = process.env.LIVE ?? 'http://127.0.0.1:7411';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function post(path, body) {
    const r = await fetch(BASE + path, { method: 'POST', body });
    return r.json();
}
async function ev(expr) {
    const j = await post('/eval', expr);
    if (j.error) throw new Error(`eval: ${j.error}\n  in: ${expr.slice(0, 200)}`);
    return j.value;
}
const cdp = (method, params = {}) => post('/cdp', JSON.stringify({ method, params }));
const key = (k) => post('/key', k);
async function click(x, y, n = 1) {
    for (let c = 1; c <= n; c++) {
        await post('/mouse', JSON.stringify({ type: 'mousePressed', x, y, button: 'left', clickCount: c }));
        await post('/mouse', JSON.stringify({ type: 'mouseReleased', x, y, button: 'left', clickCount: c }));
        if (c < n) await sleep(60);
    }
}
const type = (text) => cdp('Input.insertText', { text });
async function waitFor(expr, { timeout = 30000, every = 250, label = expr } = {}) {
    const t0 = Date.now();
    for (;;) {
        const v = await ev(expr).catch(() => undefined);
        if (v) return v;
        if (Date.now() - t0 > timeout) throw new Error(`timeout: ${label}`);
        await sleep(every);
    }
}
const errors = () => fetch(BASE + '/errors').then((r) => r.json());
const shot = (out) => fetch(`${BASE}/shot?out=${encodeURIComponent(out)}`).then((r) => r.json());

const PAGE = process.argv[2] ?? 'dcic-4-flag';
const st = async (label, expr) => { const v = await ev(expr); console.log(label, String(JSON.stringify(v)).slice(0, 300)); return v; };
const results = [];
const ok = (name, cond, detail = '') => { results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ' — ' + detail}`); console.log(results.at(-1)); };
const toggle = () => ev(`__lit.stageToggle(); return 1`);
const tapeView = `return { chunks: __lit.tapeCut().chunks, dirs: __lit.tapeCut().dirs.map(d => d.kind + '@' + d.at) }`;
await cdp('Page.reload'); await sleep(2000);
await waitFor(`typeof __lit !== "undefined" && !!__lit.doc && !!__lit.publishPages`, { timeout: 120000 }); await sleep(1500); await errors();
await ev(`await __lit.openPage(${JSON.stringify(PAGE)}); return 1`); await sleep(1500);
const before = await st('tape before', tapeView);
const card1 = await ev(`__lit.doc.cards().find(c => c.kind === 'prose' && !c.text.startsWith('//'))?.id`);
const waitName = (before.dirs.find((d) => d.startsWith('wait@')) ?? '').split('@')[1];
const waitAt = Number(waitName && before.dirs.find((d) => d.startsWith('wait@')).split('@')[1]);
const trig = await ev(`(__lit.doc.cards().find(c => c.text.startsWith('// trigger '))?.text ?? '').split('\\n')[0].slice(11)`);
ok('lesson page open with its tape', before.chunks > 10 && !!card1 && waitAt > 6, JSON.stringify({ before, card1, waitAt, trig }));
const shifted = (dirs, from) => dirs.map((d) => { const [k, a] = d.split('@'); return `${k}@${Number(a) >= from ? Number(a) + 1 : a}`; });
// ── a retake at chunk 6: an edit to the first card early in the film ──
await ev(`void __lit.openStage(); return 1`); await waitFor(`!!__lit.stage`); await sleep(400);
await toggle(); await sleep(200); // pause
await ev(`void __lit.stageSeek(6); return 1`); await waitFor(`__lit.stage.i === 6 && !__lit.stage.busy`); await sleep(300);
await ev(`__lit.stageEdit(true); return 1`); await sleep(200);
const p0 = await ev(`__lit.stage.pending`);
ok('nothing pending before the author types', p0 === 0, String(p0));
const t6 = await ev(`__lit.doc.cards().find(c => c.id === ${JSON.stringify(card1)})?.text ?? null`);
ok('the replica at 6 holds the first card', !!t6, String(t6).slice(0, 60));
await ev(`__lit.doc.spliceCard(${JSON.stringify(card1)}, 0, 0, 'RETAKE: '); __lit.doc.dirty(); __lit.syncCards(); return 1`); await sleep(400);
ok('the edit is pending', (await ev(`__lit.stage.pending`)) > 0);
await toggle(); await sleep(600); // play → fold
const after = await st('after play', `({ i: __lit.stage.i, n: __lit.stage.n, retakes: __lit.stage.retakes, pending: __lit.stage.pending, dirs: __lit.stage.dirs.map(d => d.kind + '@' + d.at), status: __lit.status })`);
ok('one retake folded as chunk 6', after.retakes === 1 && after.n === before.chunks + 1 && after.pending === 0, JSON.stringify(after));
ok('directions at or past the point moved by one', after.dirs.join(',') === shifted(before.dirs, 5).join(','), `${after.dirs.join(',')} vs ${shifted(before.dirs, 5).join(',')}`);
await toggle(); await sleep(200); // pause
await ev(`void __lit.exitStage(); return 1`); await waitFor(`!__lit.stage`); await sleep(800);
const origin = await st('origin after', `return { text: __lit.doc.cards().find(c => c.id === ${JSON.stringify(card1)})?.text.slice(0, 40), tape: { chunks: __lit.tapeCut().chunks, dirs: __lit.tapeCut().dirs.map(d => d.kind + '@' + d.at) } }`);
ok('the origin page took the retake', String(origin.text).startsWith('RETAKE: '), origin.text);
ok('the tape card holds the retake and the shifted cut', origin.tape.chunks === before.chunks + 1 && origin.tape.dirs.join(',') === shifted(before.dirs, 5).join(','), JSON.stringify(origin.tape));
// ── the film: the fix shows before the stop, later chunks still land ──
await ev(`void __lit.openStage(); return 1`); await waitFor(`!!__lit.stage`); await sleep(300);
if (!(await ev(`__lit.stage.playing`))) await toggle();
await waitFor(`__lit.stage?.wait === ${JSON.stringify(trig)}`, { timeout: 180000, label: 'halt' }); await sleep(800);
const atHalt = await st('at the halt', `({ i: __lit.stage.i, cards: __lit.doc.cards().length, first: __lit.doc.cards().find(c => c.id === ${JSON.stringify(card1)})?.text.slice(0, 20) })`);
ok('the retake shows at the halt, which moved by one', String(atHalt.first).startsWith('RETAKE: ') && atHalt.i === waitAt + 2, JSON.stringify(atHalt));
await toggle(); await sleep(300); // skip the wait
await waitFor(`__lit.stage?.done`, { timeout: 180000 }); await sleep(1200);
const n0 = await ev(`__lit.doc.cards().length`);
await ev(`void __lit.exitStage(); return 1`); await waitFor(`!__lit.stage`); await sleep(500);
const nOrigin = await ev(`__lit.doc.cards().length - 1`); // minus the pedal
ok('every later chunk still landed on top of the retake', n0 === nOrigin, `${n0} vs ${nOrigin}`);
// ── a direct edit on the page, then page tape extends the card ──
const last = await ev(`__lit.doc.cards().filter(c => c.kind === 'prose' && !c.text.startsWith('//')).at(-1).id`);
await ev(`const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(last)}); __lit.doc.spliceCard(c.id, c.text.length, 0, '\\n\\n_Added on the page after the tape was cut._'); __lit.doc.dirty(); __lit.syncCards(); return 1`);
await sleep(1200);
await ev(`await __lit.snapshotPageTape(); return 1`); await sleep(800);
const ext = await st('after page tape', `return { status: __lit.status, pedals: __lit.doc.cards().filter(c => c.text.startsWith('// edittape')).length, tape: { chunks: __lit.tapeCut().chunks, dirs: __lit.tapeCut().dirs.map(d => d.kind + '@' + d.at) } }`);
ok('page tape extended the one card, cut kept', ext.pedals === 1 && ext.tape.chunks > before.chunks + 1 && ext.tape.dirs.join(',') === shifted(before.dirs, 5).join(',') && /extended/.test(ext.status), JSON.stringify(ext));
await ev(`void __lit.openStage(); return 1`); await waitFor(`!!__lit.stage`); await sleep(300);
if (!(await ev(`__lit.stage.playing`))) await toggle();
await waitFor(`__lit.stage?.wait === ${JSON.stringify(trig)}`, { timeout: 180000 }); await toggle(); await waitFor(`__lit.stage?.done`, { timeout: 180000 }); await sleep(1500);
const fin = await st('film end', `({ cards: __lit.doc.cards().length, pedalShown: __lit.cards.filter(c => c.text.startsWith('// edittape')).length, pedalInDoc: __lit.doc.cards().filter(c => c.text.startsWith('// edittape')).length, lastText: __lit.doc.cards().find(c => c.id === ${JSON.stringify(last)})?.text.slice(-45) })`);
ok('the direct edit plays at the end; the replica hides its own pedal', String(fin.lastText).includes('after the tape was cut') && fin.pedalShown === 0 && fin.pedalInDoc === 1, JSON.stringify(fin));
await ev(`void __lit.exitStage(); return 1`); await waitFor(`!__lit.stage`);
console.log('errors', (await errors()).value?.filter((e) => !/7347/.test(e)));
console.log('\n' + results.join('\n'));
