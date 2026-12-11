// The offline field guide (`work/ohio-birds`), driven like a reader:
// real pointer presses and key events, no synthetic DOM events.
//   1. The baked page opens with its guide figure, plate spread and
//      sixteen species cards, all checks green.
//   2. A real click lands in the search widget (a draw-mode card face
//      used to swallow it) and fast typing filters the guide.
//   3. Two radio widgets on one page keep their own choice.
//   4. A click in the guide figure selects a bird (the `let` rewrite).
//   5. Fast arrow keys in the figure all land and the source still
//      parses (each `respond` once measured a stale span).
//   6. The quiz: a key answer after a click goes to the picture, not
//      the search box that held focus; Enter asks the next question.
//   7. With the network cut, the open guide still searches and quizzes.
//   8. A cold reload with the network cut, for the tab and its service
//      worker, boots the app from the kept shell (offline_shell_try.js
//      proves the shell cache in detail) and the guide opens again.
//
//     node e2e/fieldguide_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';

const PAGE = 'work/ohio-birds';
const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// The pokes the guide figure shows, by their `on` names.
const pokes = () => ev(`[...document.querySelectorAll('.figpin .vizpoke')].map((e) => e.getAttribute('aria-label'))`);
const birdsListed = async () => (await pokes()).filter((p) => p.startsWith('bird:')).map((p) => p.slice(5));
const guideLine = () => ev(`__lit.doc.source().split('\\n').find((l) => l.startsWith('let guide')) ?? ''`);
const widgetText = (name) => ev(`(__lit.doc.cards().find((c) => c.kind === 'widget' && c.text.startsWith(${JSON.stringify(name + '\n')}))?.text ?? '')`);

/// Bring a card's plane rect into view, then the centre of `sel`'s box.
async function screenPoint(cardExpr, sel) {
    await ev(`(() => { const c = (${cardExpr}); __lit.centerOn(c.x + 360, c.y + 160); })()`);
    await sleep(400);
    return ev(`(() => { const el = ${sel}; if (!el) return null; const r = el.getBoundingClientRect(); return [r.left + Math.min(40, r.width / 2), r.top + r.height / 2]; })()`);
}
const FIG_CARD = `__lit.cards.find((c) => c.kind === 'prose' && c.text.includes('#fig("guide")'))`;
async function poke(on) {
    const p = await screenPoint(FIG_CARD, `[...document.querySelectorAll('.figpin .vizpoke')].find((e) => e.getAttribute('aria-label') === ${JSON.stringify(on)})`);
    if (!p) throw new Error(`no poke ${on}`);
    await d.click(p[0], p[1]);
}
const SEARCH_CARD = `__lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith('search\\n'))`;
async function clickSearch() {
    const p = await screenPoint(SEARCH_CARD, `[...document.querySelectorAll('.wgtin')].find((x) => x.type === 'text')`);
    if (!p) throw new Error('no search input');
    await d.click(p[0], p[1]);
}
async function clickRadio(widget, option) {
    const card = `__lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith(${JSON.stringify(widget + '\n')}))`;
    const p = await screenPoint(card, `[...document.querySelector('.card[data-card-id="' + (${card}).id + '"]').querySelectorAll('.wgtchoice')].find((l) => l.textContent.trim() === ${JSON.stringify(option)})`);
    if (!p) throw new Error(`no radio ${widget}=${option}`);
    await d.click(p[0], p[1]);
}

try {
    await d.boot(BASE);
    // step 8's offline start needs every dev lazy chunk in the shell
    await d.waitFor(`!!navigator.serviceWorker.controller`, { timeout: 30000, label: 'the worker controls the tab' });
    await d.keepDevShell(BASE);
    await d.openPage(PAGE, { listed: true, timeout: 120000 });

    // 1. the page as shipped
    await d.waitFor(`document.querySelectorAll('.figpin .vizpoke').length >= 17`, { timeout: 120000, label: 'guide figure pokes' });
    const all = await birdsListed();
    check('the guide lists all sixteen birds', all.length === 16, all.join(' '));
    check('the plate spread mounts', await ev(`!!document.querySelector('.figpin[data-scene="plates"] canvas')`));
    const species = await ev(`__lit.cards.filter((c) => c.kind === 'prose' && c.text.includes('m.species.at(')).length`);
    check('sixteen species cards read the data', species === 16, `${species}`);
    const rep = await ev(`(async () => { const r = await __lit.agentOp('check', {}); return { err: r.compileError, n: r.results.length, ok: r.results.filter((x) => x.ok).length }; })()`);
    check('every check is green', !rep.err && rep.n > 0 && rep.ok === rep.n, JSON.stringify(rep));
    check('the page opens in the light theme', (await ev(`__lit.doc.page.metaGet('settings')`)) === '{"theme":"light"}');

    // 2. search: a real click, then typing at keyboard speed
    await clickSearch();
    check('a real click focuses the search widget', await ev(`document.activeElement?.classList.contains('wgtin')`));
    for (const k of 'river') await d.key(k);
    await d.waitFor(`[...document.querySelectorAll('.figpin .vizpoke')].filter((e) => e.getAttribute('aria-label').startsWith('bird:')).length === 4`, { label: 'river filter' });
    check('"river" finds the four river birds', (await birdsListed()).join(' ') === 'heron kingfisher eagle warbler', (await birdsListed()).join(' '));
    check('the widget keeps the query in its text', (await widgetText('search')) === 'search\ntext = river', await widgetText('search'));
    for (let i = 0; i < 5; i++) await d.key('Backspace');
    await d.waitFor(`[...document.querySelectorAll('.figpin .vizpoke')].filter((e) => e.getAttribute('aria-label').startsWith('bird:')).length === 16`, { label: 'search cleared' });

    // 3. two radio widgets, one page
    await clickRadio('group', 'woodpecker');
    await d.waitFor(`[...document.querySelectorAll('.figpin .vizpoke')].filter((e) => e.getAttribute('aria-label').startsWith('bird:')).length === 2`, { label: 'woodpecker filter' });
    check('the group radio filters to the woodpeckers', (await birdsListed()).join(' ') === 'downy redbellied', (await birdsListed()).join(' '));
    const checked = await ev(`[...document.querySelectorAll('input[type=radio]:checked')].map((i) => i.closest('label').textContent.trim())`);
    check('each radio widget keeps its own choice', checked.includes('woodpecker') && checked.includes('any'), JSON.stringify(checked));
    await clickRadio('group', 'all');
    await d.waitFor(`[...document.querySelectorAll('.figpin .vizpoke')].filter((e) => e.getAttribute('aria-label').startsWith('bird:')).length === 16`, { label: 'group reset' });

    // 4. select a bird in the figure
    await poke('bird:kingfisher');
    await d.waitFor(`(__lit.doc.source().split('\\n').find((l) => l.startsWith('let guide')) ?? '').includes('"kingfisher"')`, { label: 'select kingfisher' });
    check('a click in the figure rewrites the guide state', (await guideLine()).includes('"kingfisher"'), await guideLine());

    // 5. fast keys into the picture
    // r[verify program.livelit.key]
    for (let i = 0; i < 4; i++) await d.key('ArrowDown');
    await d.waitFor(`(__lit.doc.source().split('\\n').find((l) => l.startsWith('let guide')) ?? '').includes('"oriole"')`, { label: 'four arrows land', timeout: 20000 });
    const line = await guideLine();
    check('four fast arrows move four birds down', line.includes('"oriole"'), line);
    check('the rewritten state is one well-formed literal', /^let guide = Guide \{[^{}]*\}$/.test(line), line);

    // 6. the quiz, keys after a click
    await clickSearch();
    await poke('quiz');
    await d.waitFor(`[...document.querySelectorAll('.figpin .vizpoke')].some((e) => e.getAttribute('aria-label').startsWith('answer:'))`, { label: 'quiz opens' });
    const answers = (await pokes()).filter((p) => p.startsWith('answer:'));
    check('the quiz offers four answers', answers.length === 4, answers.join(' '));
    check('the press took focus from the search box', !(await ev(`document.activeElement?.classList.contains('wgtin')`)));
    await d.key('4');
    await d.waitFor(`/picked\\s*[:=]\\s*"[a-z]+"/.test(__lit.doc.source().split('\\n').find((l) => l.startsWith('let guide')) ?? '')`, { label: 'answer lands', timeout: 20000 });
    check('a typed answer reaches the quiz', /asked\s*[:=]\s*1\b/.test(await guideLine()), await guideLine());
    check('…and not the search box', /^search\ntext = (""|)$/.test(await widgetText('search')), await widgetText('search'));
    await d.key('Enter');
    await d.waitFor(`/quiz\\s*[:=]\\s*2\\b/.test(__lit.doc.source().split('\\n').find((l) => l.startsWith('let guide')) ?? '')`, { label: 'next question' });
    check('Enter asks the next question', true);

    // 7. the network goes away, for the tab and for its service worker
    const net = await d.setOffline(true);
    check('the network is really down', net.tab === 'down' && net.worker === 'down', JSON.stringify(net));
    await poke('quiz');
    await d.waitFor(`/quiz\\s*[:=]\\s*0\\b/.test(__lit.doc.source().split('\\n').find((l) => l.startsWith('let guide')) ?? '')`, { label: 'quiz closes offline' });
    await clickSearch();
    for (const k of 'yellow') await d.key(k);
    await d.waitFor(`(__lit.doc.cards().find((c) => c.kind === 'widget' && c.text.startsWith('search\\n'))?.text ?? '').endsWith('yellow')`, { label: 'offline typing' });
    await d.waitFor(`[...document.querySelectorAll('.figpin .vizpoke')].filter((e) => e.getAttribute('aria-label').startsWith('bird:')).length < 16`, { label: 'offline filter' });
    const yellow = await birdsListed();
    check('offline, the open guide still searches', yellow.includes('goldfinch') && yellow.includes('warbler'), yellow.join(' '));
    await poke('bird:warbler');
    await d.waitFor(`(__lit.doc.source().split('\\n').find((l) => l.startsWith('let guide')) ?? '').includes('"warbler"')`, { label: 'offline select' });
    check('offline, a click still selects a bird', true);

    // 8. a cold start with no network
    // r[verify app.offline.cold-start]
    await ev('__lit.doc.flush?.()');
    await d.waitForIdle();
    await ev('window.__fieldguideOld = 1');
    await d.send('Page.reload', {});
    await d.waitFor(`!window.__fieldguideOld && !!(window.__lit && __lit.cards !== undefined)`, { timeout: 120000, label: 'offline cold boot' });
    check('a cold reload with the network down boots the app', true);
    await d.openPage(PAGE, { timeout: 120000 });
    // the offline search ("yellow") and the selection were saved offline
    await d.waitFor(`[...document.querySelectorAll('.figpin .vizpoke')].some((e) => e.getAttribute('aria-label') === 'bird:warbler')`, { timeout: 120000, label: 'guide figure after the offline boot' });
    const kept = await birdsListed();
    check('…and the guide opens with the offline search still applied', kept.includes('goldfinch') && kept.includes('warbler') && kept.length < 16, kept.join(' '));
    check('…on the bird selected offline', (await guideLine()).includes('"warbler"'), await guideLine());
    await d.setOffline(false);
} catch (e) {
    console.log(`  FAIL ${e.message}`);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'fieldguide: all ok' : 'fieldguide: FAILED');
process.exit(ok ? 0 : 1);
