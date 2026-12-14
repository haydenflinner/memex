// Sharing rules that outlive the sheet's design: the audience chip opens
// the send sheet instead of cycling access; a private page sent to one
// handle edits live both ways once the receiver accepts it; listing is
// its own toggle and never changes access; a refused page offers request
// access, and the grant files the page without a second question;
// make-a-copy makes a page the copier owns. The sheet's own surfaces
// (picker, tray, phone layout, circles) are the send-sheet scene's (`scenes/send-sheet.lina`).
//
// r[verify share.sheet] r[verify share.listed-toggle] r[verify share.request]
//
//     node e2e/share_sheet_try.js
import { elapse } from './drive.js';
import { startNet } from './livenet.js';
import { acceptSent } from './sent.js';

const net = await startNet();
const [A, B, C] = await net.browsers(3);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const N = (expr) => `__lit.network()${expr}`;
const so = (expr) => `__lit.social()${expr}`;
const S = (d, expr) => d.eval(so(expr), true);
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const js = JSON.stringify;
const addCard = (d, text, y = 40) => d.eval(`__lit.doc.addCard(40, ${y}, 400, 'code', ${js(text)}); __lit.syncCards()`, true);
const cardOn = (d, text, timeout = 60000) =>
    d.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${js(text)}))`, { timeout, label: `card "${text}"` });
// Close the share sheet the way a person does: press the scrim beside
// the sheet. The middle of the scrim lies under the sheet.
const closeSheet = async (d) => {
    const at = await d.eval(`(() => {
        const sheet = document.querySelector('.sendsheet');
        const scrim = document.querySelector('.sendscrim');
        if (!sheet || !scrim) return null;
        const r = sheet.getBoundingClientRect();
        const W = window.innerWidth, H = window.innerHeight;
        const spots = [[r.left / 2, r.top + r.height / 2], [(r.right + W) / 2, r.top + r.height / 2], [W / 2, (r.bottom + H) / 2]];
        for (const [x, y] of spots) if (document.elementFromPoint(x, y) === scrim) return { x, y };
        return null;
    })()`);
    if (!at) throw new Error('no free spot on the scrim beside the share sheet');
    await d.click(at.x, at.y);
    await until(d, `!document.querySelector('.sendsheet')`, 'the sheet closes', 15000);
};

try {
    // A desktop window. The bar hides the audience chip under 880 px
    // (`.deskbar.compact .db-privacy`), and this suite is about that chip.
    for (const d of [A, B, C]) await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    for (const d of [A, B, C]) await d.boot(net.url);
    for (const d of [A, B, C]) await until(d, N('.connected'), 'linked to the host', 120000);
    const names = ['alice', 'bob', 'carol'];
    for (const [i, d] of [A, B, C].entries()) {
        await d.eval(N(`.create(${js(names[i])})`), true);
        const err = await d.eval(N(`.claim(${js(names[i])})`), true);
        if (err) throw new Error(`claim ${names[i]}: ${err}`);
    }
    const [pa, pb, pc] = await Promise.all([A, B, C].map((d) => d.eval(N('.person'))));
    ok('three persons with handles', !!(pa && pb && pc));

    // ── a fresh private page ──
    await A.openPage('shared-room');
    await addCard(A, 'fn owner_wrote() { 1 }');
    const aLocal = await A.eval('__lit.doc.id');
    await until(A, `!!${N(`.rosterOf(${js(aLocal)})`)}`, 'shared-room gets a roster', 60000);
    const roster = await A.eval(N(`.rosterOf(${js(aLocal)})`));
    const access = (d) => d.eval(N(`.view(${js(roster)})?.access ?? 'missing'`));
    ok('a fresh page is private', (await access(A)) === 'none', await access(A));
    ok('…and unlisted by default', !(await A.eval(N('.listed()'))));

    // ── the eye opens the share sheet (r[verify share.sheet]) ──
    await A.clickEl('.pagewho');
    await until(A, `!!document.querySelector('.sendsheet')`, 'the sheet opens', 15000);
    ok('the audience chip opens the send sheet', true);
    const line = await A.eval(`document.querySelector('.sendsheet .aud span')?.textContent.trim()`);
    ok('the sheet says who has the page', line === 'Only you can open this page.', line);
    ok('access still private after opening the sheet', (await access(A)) === 'none', await access(A));
    await closeSheet(A);

    // ── listing is its own toggle (r[verify share.listed-toggle]) ──
    await A.eval(N(`.access('read')`), true);
    await until(A, N(`.view(${js(roster)})?.access === 'read'`), 'access read');
    ok('access change did not list the page', !(await A.eval(N('.listed()'))));
    await A.eval(N(`.setListed(true)`), true);
    await until(A, N('.listed()'), 'page lists');
    ok('the page lists under its owner', true);
    ok('listing did not change access', (await access(A)) === 'read', await access(A));
    // The keeper rate-limits name records to one a second per link.
    await elapse(1500, 'name record cooldown');
    await A.eval(N(`.setListed(false)`), true);
    await until(A, `!${N('.listed()')}`, 'page unlists');
    ok('unlisting did not change access', (await access(A)) === 'read', await access(A));
    await A.eval(N(`.access('none')`), true);
    await until(A, N(`.view(${js(roster)})?.access === 'none'`), 'back to private');

    // ── share to one handle as editor, in the sheet; both edit live ──
    // Bob has published no MLS key package, like every person in the app
    // today, and this net has no MLS endpoint, like the deployed app
    // (Caddy answers 404 for /__mls/*). The share must still land: the
    // roster decides access, and the MLS add is a best-effort projection
    // (session.ts rosterMlsJoin).
    // r[verify model.roster]
    const handleBox = `.sendsheet input.handle`;
    await A.clickEl('.pagewho');
    await until(A, `!!document.querySelector(${js(handleBox)})`, 'the sheet offers a handle field', 15000);
    await A.clickEl(handleBox);
    await A.typeKeys('@bob');
    await until(A, `document.querySelector(${js(handleBox)}).value === '@bob'`, 'the handle is typed', 5000);
    await A.clickQuery(`[...document.querySelectorAll('.sendsheet .pick .roles .seg')].find((b) => b.textContent.trim() === 'can edit')`);
    await A.clickEl('.sendsheet .send');
    const bobRole = `[...document.querySelectorAll('.sendsheet .has .who')].find((l) => l.querySelector('.grow')?.textContent.trim() === '@bob')?.querySelector('select')?.value`;
    try {
        await until(A, `${bobRole} === 'write'`, 'the sheet lists @bob as an editor');
    } catch (e) {
        throw new Error(`${e instanceof Error ? e.message : e} (status: ${await A.eval('__lit.status')})`);
    }
    ok('A sends the private page to @bob as editor from the sheet', true);
    // The member list names a person by handle once the handle resolves.
    await until(A, N(`.members().some((m) => m.label === '@bob' && m.role === 'write')`), 'the roster holds @bob as a writer', 30000);
    ok('the roster holds @bob as a writer', true);
    const warned = (A.consoleAll ?? []).filter((l) => /@bob joins without MLS/.test(l));
    ok('the share warns that @bob joins without MLS, and lands', warned.length > 0, (A.consoleAll ?? []).slice(-4).join(' | '));
    // A failed MLS add leaves no group behind. Page chat moves to MLS once
    // a roster has a group, and a group of one would drop every line.
    const gate = await A.eval(N('.mlsDebug()'));
    ok('the failed MLS add leaves no group, so page chat keeps its path', gate?.hasBroadcast === false, js(gate));
    await closeSheet(A);
    await acceptSent(B, { roster });
    await until(B, `__lit.pages.some((p) => p.name === 'shared-room' && p.id.startsWith('library-'))`, 'the accepted page files for B', 90000);
    // Open the filed share by its entry id — what tapping the page row
    // does. A bare name never answers for a library mirror
    // (sync.mirror.bare-name), it would mint a local shadow.
    const bEntry = await B.eval(`__lit.pages.find((p) => p.name === 'shared-room' && p.id.startsWith('library-')).id`);
    await B.eval(`__lit.openPageId(${js(bEntry)})`, true);
    await until(B, `__lit.doc && __lit.doc.id === ${js(bEntry)}`, 'B mounts the shared page', 30000);
    await cardOn(B, 'fn owner_wrote() { 1 }', 120000);
    ok('B reads the shared page', true);
    await addCard(B, 'fn guest_wrote() { 2 }', 160);
    await cardOn(A, 'fn guest_wrote() { 2 }');
    ok("B's edit reaches A live", true);
    await addCard(A, 'fn owner_again() { 3 }', 280);
    await cardOn(B, 'fn owner_again() { 3 }');
    ok("A's edit reaches B live", true);

    // ── a refused page offers request access (r[verify share.request]) ──
    // The name is listed again so `@alice/shared-room` resolves; C has
    // no role on the page, so the wire lookup lands on the refusal.
    await A.eval(N(`.setListed(true)`), true);
    await until(A, N('.listed()'), 'the name lists again');
    // The wire lookup answers 'pending' on a cold cache and openPage
    // doesn't retry — a person taps again, so the test does too.
    for (let i = 0; i < 8; i++) {
        if (await C.eval(so(`.toasts().some((t) => t.kind === 'ask')`), true)) break;
        await C.eval(`__lit.openPage('@alice/shared-room')`, true);
        await elapse(2500, 'wire lookup');
    }
    await until(C, so(`.toasts().some((t) => t.kind === 'ask' && /isn't shared with you/.test(t.title))`), 'refusal offers request access', 45000);
    ok('the refusal is one button, not a dead end', true);
    const asked = await S(C, `.actOn('ask', 'request access')`);
    ok('C asks for access', asked === undefined || asked === null || asked === '', String(asked));
    await until(A, so(`.accessReqs.some((r) => r.page === ${js(roster)} && r.person === ${js(pc)})`), 'A holds the request', 45000);
    await until(A, so(`.toasts().some((t) => t.kind === 'request' && /asks to see/.test(t.title))`), 'the request toasts', 15000);
    ok('the owner gets the request as a note they can grant', true);
    const granted = await S(A, `.actOn('request', 'can edit')`);
    ok('one grant action', granted === undefined || granted === null || granted === '', String(granted));
    // C asked for this page, so the grant is the answer: it files
    // without waiting in the tray (r[verify send.arrive.wait]).
    await until(C, `__lit.pages.some((p) => p.name === 'shared-room' && p.id.startsWith('library-'))`, 'the grant files the page for C', 90000);
    ok('a page C asked for does not wait in the tray', (await C.eval(N('.arrivals().length'))) === 0);
    const cEntry = await C.eval(`__lit.pages.find((p) => p.name === 'shared-room' && p.id.startsWith('library-')).id`);
    // The filing's own open is still in flight; a tap before the first
    // bytes land answers "hasn't loaded yet" and a person taps again.
    for (let i = 0; i < 10; i++) {
        if (await C.eval(`__lit.doc && __lit.doc.id === ${js(cEntry)}`, true)) break;
        await C.eval(`__lit.openPageId(${js(cEntry)})`, true);
        await elapse(3000, 'the page fills');
    }
    await until(C, `__lit.doc && __lit.doc.id === ${js(cEntry)}`, 'C mounts the shared page', 30000);
    await cardOn(C, 'fn owner_wrote() { 1 }', 90000);
    ok('C opens the page after one grant', true);
    await addCard(C, 'fn carol_joined() { 4 }', 400);
    await cardOn(A, 'fn carol_joined() { 4 }');
    ok("C's edit reaches A — the grant gave real write", true);
    await until(A, `!(${so(`.accessReqs.some((r) => r.page === ${js(roster)})`)})`, 'the request clears');

    // ── make a copy: a new page the copier owns ──
    await C.eval(N('.copyPage()'), true);
    await until(C, `__lit.doc && !__lit.doc.id.startsWith('library-') && __lit.pages.some((p) => /my copy/.test(p.name))`, 'the copy files itself', 60000);
    const copyLocal = await C.eval('__lit.doc.id');
    ok('the copy is a new page, not the shared one', !copyLocal.startsWith('library-'), copyLocal);
    await until(C, `!!${N(`.rosterOf(${js(copyLocal)})`)}`, 'the copy gets its own roster', 90000);
    const copyRoster = await C.eval(N(`.rosterOf(${js(copyLocal)})`));
    ok('the copy roster is new', copyRoster !== roster, copyRoster);
    await until(C, N(`.role(${js(copyRoster)}) === 'admin'`), 'the copier administers the copy', 60000);
    ok('make a copy makes a page the copier owns', true);
} catch (e) {
    results.push(`FAIL threw — ${e instanceof Error ? e.message : e}`);
} finally {
    for (const r of results) console.log(r);
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    await net.stop();
    process.exit(fails ? 1 : 0);
}
