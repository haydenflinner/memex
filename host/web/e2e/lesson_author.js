// Author a taped lesson through the real UI, then watch it as a viewer.
//
//   node e2e/live.js --port 7411            # a live app session (see .claude/skills/app-live)
//   node e2e/lesson_author.js lessons/taped/l1.txt [--no-verify] [--no-publish]
//
// The lesson script (lessons/taped/*.txt) is cards in order (prose,
// code, `// trigger` cards) and where the film should wait:
//
//   @page <name>
//   --- prose [note: caption]        a typeset card (the caption lands as an `n` line)
//   --- code                         a Mimas card
//   --- trigger <name>               its lines are the trigger's conditions
//   --- wait <name> [note: caption]  halt here until the trigger fires;
//       solve: old => new            the viewer's edit to the last code card
//       solve                        (or a block: old lines, a `=>` line, new lines)
//
// Authoring is the UI's own gestures over CDP: double-click blank paper,
// pick a kind in the here-menu, type the card line by line (the doc
// commits on a 400 ms save debounce, so a pause past that between lines
// makes each line its own tape chunk), ␣ "page tape", the stage's cut
// mode (`t` + a trigger name, `n` + a caption, `w`). Then the viewer's
// run: play, halt, solve each exercise in place, resume, finish. The
// page must end all green with the viewer's text kept. The page is
// exported as `<out>/<name>.loro` and published into the joined library.
//
// Environment: LIVE (default http://127.0.0.1:7411), OUT (default
// e2e/out), GAP (ms between typed lines, default 800).
//
// r[verify edittape.cut.wait] r[verify edittape.wait.guard] r[verify edittape.wait.frame]
// r[verify trigger.card] r[verify trigger.checks] r[verify trigger.chip]
import { writeFileSync, mkdirSync, readFileSync } from 'node:fs';

// ── the live session over HTTP ──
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
// The authoring run is the user: when a page asks to read another
// (readgrant.ts), grant it the way an Allow click would. The grant goes
// into the same `nina:read-ok` store, and the asking session's next poll
// reads through. The app's Allow button still takes trusted clicks only.
const GRANT_READS = `const a = __lit.readAsk; if (!a) return 0;
    const k = 'nina:read-ok'; const all = JSON.parse(localStorage.getItem(k) ?? '{}');
    all[a.pageId] = [...new Set([...(all[a.pageId] ?? []), ...a.items])];
    localStorage.setItem(k, JSON.stringify(all)); return 1;`;
async function waitFor(expr, { timeout = 30000, every = 250, label = expr } = {}) {
    const t0 = Date.now();
    for (;;) {
        await ev(GRANT_READS).catch(() => 0);
        const v = await ev(expr).catch(() => undefined);
        if (v) return v;
        if (Date.now() - t0 > timeout) throw new Error(`timeout: ${label}`);
        await sleep(every);
    }
}
const errors = () => fetch(BASE + '/errors').then((r) => r.json());
const shot = (out) => fetch(`${BASE}/shot?out=${encodeURIComponent(out)}`).then((r) => r.json());

// ── the lesson script ──

async function loadLesson(path) {
    const src = readFileSync(path, 'utf8');
    const lines = src.split('\n');
    let name = null;
    const steps = [];
    let cur = null;
    const flush = () => {
        if (!cur) return;
        const body = cur.lines.join('\n').replace(/\n+$/, '');
        if (cur.kind === 'prose') steps.push({ prose: body, note: cur.note });
        else if (cur.kind === 'code') steps.push({ code: body });
        else if (cur.kind === 'trigger') steps.push({ trigger: cur.name, conds: body.split('\n').filter((l) => l.trim()) });
        else if (cur.kind === 'wait') {
            // `solve: old => new` on one line, or a block:
            //   solve
            //   old lines…
            //   =>
            //   new lines…
            const solve = [];
            let blk = null;
            for (const l of body.split('\n')) {
                const m = /^solve:\s(.*?) => (.*)$/.exec(l);
                if (m) { solve.push([m[1], m[2]]); continue; }
                if (l === 'solve') { blk = { a: [], b: null }; solve.push(blk); continue; }
                if (blk && l === '=>') { blk.b = []; continue; }
                if (blk) { (blk.b ?? blk.a).push(l); continue; }
                if (l.trim()) throw new Error(`${path}: bad wait line: ${l}`);
            }
            for (let i = 0; i < solve.length; i++)
                if (!Array.isArray(solve[i])) solve[i] = [solve[i].a.join('\n'), (solve[i].b ?? []).join('\n')];
            steps.push({ wait: cur.name, note: cur.note, solve });
        }
        cur = null;
    };
    for (const l of lines) {
        const page = /^@page\s+(\S+)/.exec(l);
        if (page) { name = page[1]; continue; }
        const head = /^--- (prose|code|trigger|wait)(?:\s+(\S+))?(?:\s+\[note:\s*(.*)\])?\s*$/.exec(l);
        if (head) { flush(); cur = { kind: head[1], name: head[2], note: head[3], lines: [] }; continue; }
        if (cur) cur.lines.push(l);
        else if (l.trim()) throw new Error(`${path}: text before the first card: ${l}`);
    }
    flush();
    if (!name) throw new Error(`${path}: no @page line`);
    return { name, steps };
}

// ── the viewer's run ──

async function verify(spec, { S = '.', publish = true, log = console.log, ux = (s) => log('UX:', s) } = {}) {
    const waits = spec.steps.filter((s) => s.wait);
    // Which card a wait watches: the trigger card's `checks pass in "<head>"`.
    const trig = Object.fromEntries(spec.steps.filter((s) => s.trigger).map((s) => [s.trigger, s.conds ?? []]));
    const headOf = (name) => {
        const m = /checks pass in\s+"?([^"]+)"?/i.exec(trig[name]?.[0] ?? '');
        return m ? m[1].trim().toLowerCase() : null;
    };
    if (await ev(`__lit.doc.name() !== ${JSON.stringify(spec.name)} || !__lit.stage`)) {
        if (await ev(`!!__lit.stage`)) { await ev(`void __lit.exitStage(); return 1`); await waitFor(`!__lit.stage`); }
        if (await ev(`__lit.doc.name() !== ${JSON.stringify(spec.name)}`)) {
            await ev(`await __lit.openPage(${JSON.stringify(spec.name)}); return 1`);
            await waitFor(`__lit.doc.name() === ${JSON.stringify(spec.name)}`, { label: 'page open' });
            await sleep(800);
        }
        await ev(`void __lit.openStage(); return 1`);
        await waitFor(`!!__lit.stage`, { label: 'stage open' });
        await sleep(400);
        if (!(await ev(`__lit.stage.playing`))) await key(' ');
    }
    const n0 = await ev(`__lit.stage.n`);
    log(`tape of ${n0} chunks rolling`);
    const authorCards = spec.steps.filter((s) => s.prose !== undefined || s.code !== undefined || s.trigger).length;
    for (const w of waits) {
        await waitFor(`__lit.stage?.wait === ${JSON.stringify(w.wait)}`, { label: `halt at ${w.wait}`, timeout: 240000 });
        await sleep(600);
        const st = await ev(`({ i: __lit.stage.i, cards: __lit.doc.cards().length, locked: !!document.querySelector('.stagewait'), status: __lit.status })`);
        log(`halted at ${w.wait}: chunk ${st.i}, ${st.cards} cards, overlay ${st.locked ? 'shown' : 'MISSING'} — status: ${st.status}`);
        if (!st.locked) ux(`no .stagewait overlay at the halt for ${w.wait}`);
        await shot(`${S}/${spec.name}-halt-${w.wait}.png`);
        const head = headOf(w.wait);
        const card = await ev(`__lit.doc.cards().find(c => c.kind === 'code' && (c.text ?? '').split('\\n')[0].trim().toLowerCase().startsWith(${JSON.stringify(head ?? '\u0000')})) ?? __lit.doc.cards().filter(c => c.kind === 'code').at(-1)`);
        if (!card) throw new Error(`no exercise card for ${w.wait}`);
        // Are the checks red before the viewer touches anything?
        const rep0 = await ev(`JSON.parse(JSON.stringify(__lit.report))`);
        log(`  checks before solving: ${rep0.results?.filter((r) => r.ok).length}/${rep0.results?.length} ok${rep0.compileError ? ' · COMPILE ERROR ' + rep0.compileError : ''}`);
        let text = card.text;
        for (const [a, b] of w.solve ?? []) {
            if (!text.includes(a)) throw new Error(`solve: ${JSON.stringify(a)} not in the exercise card:\n${text}`);
            text = text.replace(a, b);
        }
        await ev(`__lit.doc.spliceCard(${JSON.stringify(card.id)}, 0, ${card.text.length}, ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); return 1`);
        await waitFor(`!__lit.stage?.wait`, { label: `resume after ${w.wait}`, timeout: 60000 });
        log(`  resumed after ${w.wait} — status: ${await ev(`__lit.status`)}`);
        w._card = card.id;
        w._text = text;
    }
    await waitFor(`__lit.stage?.done`, { label: 'tape done', timeout: 300000 });
    await sleep(1500);
    const finalN = await ev(`__lit.doc.cards().length`);
    log(`done — ${finalN} cards on the replica (author wrote ${authorCards})`);
    if (finalN !== authorCards) ux(`replica ends with ${finalN} cards, the author wrote ${authorCards}`);
    for (const w of waits) {
        const t = await ev(`__lit.doc.cards().find(c => c.id === ${JSON.stringify(w._card)})?.text`);
        const kept = t === w._text;
        log(`  viewer's solution for ${w.wait} ${kept ? 'kept' : 'LOST'}`);
        if (!kept) { ux(`the viewer's solution for ${w.wait} did not survive the rest of the tape`); log(JSON.stringify(t)); }
    }
    await ev(`__lit.kick(); return 1`);
    await sleep(2500);
    const rep = await ev(`JSON.parse(JSON.stringify(__lit.report))`);
    log(`final report: ${rep.compileError ? 'COMPILE ERROR ' + rep.compileError : `${rep.results.filter((r) => r.ok).length}/${rep.results.length} checks ok`}`);
    if (rep.compileError || rep.results.some((r) => !r.ok)) ux(`the finished lesson is not all green: ${rep.compileError ?? rep.results.filter((r) => !r.ok).map((r) => r.name).join('; ')}`);
    await shot(`${S}/${spec.name}-done.png`);
    await ev(`void __lit.exitStage(); return 1`);
    await waitFor(`!__lit.stage`, { label: 'stage closed' });
    await sleep(500);

    mkdirSync(`${S}/out`, { recursive: true });
    const b64 = await ev(`__lit.exportDoc()`);
    writeFileSync(`${S}/out/${spec.name}.loro`, Buffer.from(b64, 'base64'));
    log(`exported out/${spec.name}.loro (${Buffer.from(b64, 'base64').length} bytes)`);
    if (publish) log('publish:', await ev(`return await __lit.publishPages([${JSON.stringify(spec.name)}])`));
    const errs = (await errors()).value?.filter((e) => !/7347/.test(e));
    if (errs?.length) log('console errors:', errs);
}


// ── authoring ──
async function author(spec, S) {
    const log = (...a) => console.log(`[${spec.name}]`, ...a);
    const findings = [];
    const ux = (s) => { findings.push(s); log('UX:', s); };

    const LINE_GAP = Number(process.env.GAP ?? 800); // ms between typed lines, the doc commits on a 400 ms save debounce, chunks cut at 300 ms gaps

    // ── the page ────────────────────────────────────────────────────────
    await ev(`await __lit.openPage(${JSON.stringify(spec.name)}); return 1`);
    await sleep(1500);
    if ((await ev(`__lit.doc.name()`)) === '') {
        // A page whose bytes were wiped reopens nameless under its id: name it.
        await ev(`__lit.doc.page.setName(${JSON.stringify(spec.name)}); __lit.doc.dirty(); return 1`);
        await sleep(800);
    }
    await waitFor(`__lit.doc.name() === ${JSON.stringify(spec.name)}`, { label: 'page open' });
    await sleep(800);
    {
        // Whatever the page holds (a fresh page's starter code card, or a
        // half-made lesson from an earlier run): clear it and forget the
        // history, so the tape's base is an empty sheet.
        const cs = await ev(`__lit.doc.cards().map(c => ({ id: c.id, kind: c.kind, text: c.text }))`);
        if (cs.length) log(`page holds ${cs.length} card(s) — clearing`);
        // A page whose stored bytes were wiped reopens as a bare doc with
        // no kind, forgetting its history would then refuse it.
        if ((await ev(`__lit.doc.page.metaGet('kind')`)) !== 'literate.page')
            await ev(`__lit.doc.page.metaSet('kind', 'literate.page'); __lit.doc.dirty(); return 1`);
        await ev(`for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); return 1`);
        await sleep(600);
        log('deleteHistory:', JSON.stringify(await ev(`return await __lit.doc.deleteHistory()`)));
        await sleep(600);
        const n = await ev(`__lit.doc.cards().length`);
        if (n !== 0) throw new Error(`page still holds ${n} cards after the clear`);
        log('base chunks:', await ev(`__lit.doc.page.tapeChunks(300).length`));
    }

    // Where the next card goes: under the last one, measured on screen.
    let nextY = 72;
    const X = 48;
    async function bottomOf(id) {
        // The card's height settles when its prose bakes (async), wait for
        // two readings 400 ms apart to agree before trusting it.
        const rect = () => ev(`(() => { const e = document.querySelector('[data-card-id=${JSON.stringify(id)}]'); if (!e) return null; const r = e.getBoundingClientRect(); return [r.left, r.bottom, r.height]; })()`);
        let r = await rect();
        for (let i = 0; i < 15; i++) {
            await sleep(400);
            const r2 = await rect();
            if (r && r2 && Math.abs(r2[2] - r[2]) < 1) { r = r2; break; }
            r = r2;
        }
        if (!r) return null;
        const [, py] = await ev(`__lit.s2p(${r[0]}, ${r[1]})`);
        return py;
    }
    async function ensureVisible(px, py) {
        // Keep the landing point on screen: center the view on it when it's off.
        const [sx, sy] = await ev(`__lit.p2s(${px}, ${py})`);
        if (sx < 40 || sy < 120 || sx > 1500 || sy > 900) {
            await ev(`__lit.centerOn(${px + 300}, ${py + 200}); return 1`);
            await sleep(300);
        }
        return ev(`__lit.p2s(${px}, ${py})`);
    }

    const chunkCount = () => ev(`__lit.doc.page.tapeChunks(300).length`);
    const cardCount = () => ev(`__lit.doc.cards().length`);

    /// A card through the UI: dblclick blank paper → here menu → letter ⏎ →
    /// type line by line → esc.
    async function typeCard(kind, text) {
        const before = await cardCount();
        const beforeIds = new Set(await ev(`return __lit.doc.cards().map((c) => c.id)`));
        // Blank paper only: a `show_` panel or a card under the point would
        // take the double-click instead. Walk down until nothing is there.
        let sx = 0, sy = 0;
        for (let tries = 0; ; tries++) {
            [sx, sy] = await ensureVisible(X, nextY);
            const under = await ev(`const e = document.elementFromPoint(${sx}, ${sy}); if (!e) return 'nothing'; if (e.closest('[data-card-id]')) return 'card'; if (e.closest('.vizpin, .cardpin')) return 'picture'; return e.tagName === 'CANVAS' ? 'paper' : e.tagName + '.' + String(e.className).slice(0, 30);`);
            if (under === 'paper') break;
            if (tries === 0) log(`  ${under} under the landing point at y=${Math.round(nextY)} — moving down`);
            if (tries > 30) throw new Error(`no blank paper found below y=${nextY} (${under})`);
            nextY += 40;
        }
        // A `show_` picture is drawn on the canvas, invisible to the DOM hit
        // test: when the double-click opens no menu, step down and try again.
        let menu = false;
        for (let tries = 0; tries < 25 && !menu; tries++) {
            await click(sx, sy, 2);
            await sleep(350);
            menu = await ev(`!!document.querySelector('.heremenu')`);
            if (menu) break;
            await key('Escape');
            await sleep(150);
            if (tries === 0) log(`  no menu at y=${Math.round(nextY)} (a picture under the point?) — stepping down`);
            nextY += 60;
            [sx, sy] = await ensureVisible(X, nextY);
        }
        if (!menu) throw new Error(`no here-menu after dblclicks down to plane ${X},${nextY}`);
        await key(kind === 'prose' ? 't' : 'c');
        await sleep(120);
        await key('Enter');
        await waitFor(`__lit.doc.cards().length === ${before + 1} && document.activeElement?.className?.includes('cm-content')`, { label: 'new card focused', timeout: 8000 });
        // the new card is the one id that wasn't there — `cards()` isn't in
        // creation order, so `.at(-1)` can name a neighbour
        const id = (await ev(`return __lit.doc.cards().map((c) => c.id)`)).find((x) => !beforeIds.has(x));
        const lines = text.split('\n');
        for (let i = 0; i < lines.length; i++) {
            const chunk = lines[i] + (i < lines.length - 1 ? '\n' : '');
            if (!chunk) continue;
            await type(chunk);
            await sleep(chunk.trim() ? LINE_GAP : 60);
        }
        await sleep(LINE_GAP);
        await key('Escape');
        await sleep(400);
        const got = await ev(`__lit.doc.cards().find(c => c.id === ${JSON.stringify(id)})?.text`);
        if (got !== text) {
            ux(`typed text differs from source in a ${kind} card (editor rewrote or dropped it)`);
            log('  want:', JSON.stringify(text).slice(0, 200));
            log('  got: ', String(JSON.stringify(got)).slice(0, 200));
            // Repair it in place, the tape shows a correction, the page is right.
            await ev(`__lit.doc.spliceCard(${JSON.stringify(id)}, 0, ${(got ?? '').length}, ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); return 1`);
            await sleep(600);
        }
        const b = await bottomOf(id);
        nextY = (b ?? nextY + 200) + 28;
        return id;
    }

    // ── author it ───────────────────────────────────────────────────────
    const marks = []; // { kind:'wait'|'note', name/text, ncards, cardId }
    const cardIds = [];
    let lastCode = null;
    for (const st of spec.steps) {
        if (st.prose !== undefined || st.code !== undefined) {
            const kind = st.prose !== undefined ? 'prose' : 'code';
            const id = await typeCard(kind, st.prose ?? st.code);
            cardIds.push(id);
            if (kind === 'code') lastCode = id;
            if (st.note) marks.push({ kind: 'note', text: st.note, ncards: cardIds.length, atStart: true });
            log(`${kind} card ${cardIds.length} typed · chunks ${await chunkCount()}`);
        } else if (st.trigger) {
            const text = `// trigger ${st.trigger}\n${(st.conds ?? ['checks pass']).join('\n')}`;
            const id = await typeCard('prose', text);
            cardIds.push(id);
            log(`trigger card ${cardIds.length} typed · chunks ${await chunkCount()}`);
        } else if (st.wait) {
            marks.push({ kind: 'wait', name: st.wait, ncards: cardIds.length, cardId: lastCode, solve: st.solve ?? [] });
            if (st.note) marks.push({ kind: 'note', text: st.note, ncards: cardIds.length, atStart: false });
        }
    }
    await sleep(600);
    console.log('errors so far', (await errors()).value?.filter((e) => !/7347/.test(e)));

    // ── the tape ────────────────────────────────────────────────────────
    await ev(`__lit.snapshotPageTape(); return 1`);
    await sleep(800);
    log('status:', await ev(`__lit.status`));
    const scan = await ev(`return await __lit.tapeScan()`);
    log(`tape: ${scan.chunks} chunks`);
    // Resolve every mark to a chunk index from the scan's card counts.
    const rows = scan.rows;
    // The page's birth carries the starter card; everything we typed comes
    // after its deletion, anchor from the last empty state on.
    let base = 0;
    for (let i = 0; i < rows.length; i++) if (rows[i].cards === 0) base = i;
    for (const m of marks) {
        const n = m.ncards;
        if (m.kind === 'wait' || !m.atStart) {
            // the last chunk at which the page holds n cards
            let at = -1;
            for (let i = base; i < rows.length; i++) if (rows[i].cards === n) at = i;
            m.at = at;
        } else {
            m.at = rows.findIndex((r, i) => i > base && r.cards === n);
        }
        if (m.at < 1) throw new Error(`could not anchor ${m.kind} (${m.name ?? m.text}) — cards never == ${n}`);
    }
    log('marks:', marks.map((m) => `${m.kind}@${m.at}${m.name ? ' ' + m.name : ''}`).join(', '));

    // ── the cut, on the stage ───────────────────────────────────────────
    await ev(`void __lit.openStage(); return 1`);
    await waitFor(`!!__lit.stage`, { label: 'stage open' });
    await sleep(500);
    await ev(`__lit.stageEdit(true); return 1`);
    async function seekTo(i) {
        await ev(`void __lit.stageSeek(${i}); return 1`);
        await waitFor(`__lit.stage && __lit.stage.i === ${i} && !__lit.stage.busy`, { label: `seek ${i}`, timeout: 30000 });
        await sleep(150);
    }
    async function draft(k, text) {
        await key(k);
        await sleep(200);
        const has = await ev(`!!document.querySelector('.cutinput')`);
        if (!has) throw new Error(`no draft input after '${k}'`);
        const focused = await ev(`document.activeElement?.className?.includes('cutinput')`);
        if (!focused) {
            if (!findings.some((f) => f.includes('cut input'))) ux(`after '${k}' the cut input is not focused — the author must click into it`);
            await ev(`document.querySelector('.cutinput').focus(); return 1`);
        }
        await type(text);
        await sleep(100);
        await key('Enter');
        await sleep(200);
    }
    for (const m of marks) {
        if (m.kind === 'wait') {
            await seekTo(m.at + 1); // `t` anchors at s.i - 1
            await draft('t', m.name);
        } else {
            await seekTo(m.at); // `n` anchors at s.i
            await draft('n', m.text);
        }
    }
    log('dirs:', JSON.stringify(await ev(`JSON.parse(JSON.stringify(__lit.stage.dirs))`)));
    await key('w');
    await sleep(1200);
    log('status:', await ev(`__lit.status`));
    const warn = await ev(`__lit.stage?.warn ?? null`);
    if (warn) log('WARN from the scan:', warn);
    await ev(`__lit.stageEdit(false); return 1`);
    await ev(`void __lit.exitStage(); return 1`);
    await waitFor(`!__lit.stage`, { label: 'stage closed' });
    await sleep(500);
    log('tape card:', JSON.stringify(await ev(`__lit.tapeCut()`)));

    // ── the viewer's run, then keep it ──────────────────────────────────
    if (!process.argv.includes('--no-verify')) {
        await verify(spec, { S, publish: !process.argv.includes('--no-publish'), log, ux });
    }
    return findings;
}

const specPath = process.argv[2];
if (!specPath) {
    console.error('usage: node e2e/lesson_author.js lessons/taped/l1.txt [--no-verify] [--no-publish]');
    process.exit(2);
}
const OUT = process.env.OUT ?? new URL('./out', import.meta.url).pathname;
const findings = await author(await loadLesson(specPath), OUT);
if (findings.length) console.log('\nUX findings:\n- ' + findings.join('\n- '));
