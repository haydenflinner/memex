// The social layer end to end (social.ts): three browsers on a real
// keeper and relay. Friends by handle, presence with a sealed status,
// joining a friend's page, recent players, a direct chat, a party whose
// voice keeps going while its members move between pages, a ring,
// party chat, unfriending (the host ends the sub at once) and blocking.
//
//     node e2e/social_try.js
import { elapse } from './drive.js';
import { startNet } from './livenet.js';
import { fileURLToPath } from 'node:url';

const net = await startNet();
const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    '--mute-audio',
];
const [A, B, C] = await net.browsers(3, { args: MEDIA_ARGS });
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const so = (expr) => `__lit.social()${expr}`;
const S = (d, expr) => d.eval(so(expr), true);
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const js = JSON.stringify;
/// SOCIAL_SHOT=<prefix>: screenshots of the guide and a ringing call, for eyeballing.
const shot = async (d, name) => {
    if (!process.env.SOCIAL_SHOT) return;
    const { writeFileSync } = await import('node:fs');
    await elapse(600, 'paint');
    const png = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${process.env.SOCIAL_SHOT}-${name}.png`, Buffer.from(png.data, 'base64'));
};

try {
    for (const d of [A, B, C]) await d.boot(net.url);
    for (const d of [A, B, C]) await until(d, `__lit.network().connected`, 'linked to the host', 120000);
    const names = ['alice', 'bob', 'carol'];
    for (const [i, d] of [A, B, C].entries()) {
        await d.eval(`__lit.network().create(${js(names[i])})`, true);
        const err = await d.eval(`__lit.network().claim(${js(names[i])})`, true);
        if (err) throw new Error(`claim ${names[i]}: ${err}`);
    }
    for (const d of [A, B, C]) await until(d, so('.ready'), 'social page made', 60000);
    const [pa, pb, pc] = await Promise.all([A, B, C].map((d) => d.eval(`__lit.network().person`)));
    const [da, db] = await Promise.all([A, B].map((d) => d.eval(`__lit.network().device`)));
    ok('three persons with handles and social pages', !!(pa && pb && pc));

    // ── friends ──
    await S(A, `.add('@bob')`);
    await until(B, so(`.toasts().some((t) => t.kind === 'request' && t.person === ${js(pa)})`), 'B gets the request');
    ok('a friend request pops up', true);
    const err1 = await S(B, `.actOn('request', 'accept')`);
    await until(A, so(`.state(${js(pb)}) === 'friend'`), 'A sees the friendship');
    await until(B, so(`.state(${js(pa)}) === 'friend'`), 'B sees the friendship');
    ok('accepting makes both friends', !err1, err1);
    await until(A, so(`.toasts().some((t) => /now your friend/.test(t.title))`), 'A told', 15000);
    ok('the asker hears it was accepted', true);

    // ── presence ──
    await until(A, so(`.presence(${js(pb)}).online`), 'A sees B online', 20000);
    ok('a friend shows online', true);
    await S(B, `.shown('busy', 'raiding')`);
    await until(A, `(() => { const p = __lit.social().presence(${js(pb)}); return p.st?.s === 'busy' && p.st?.msg === 'raiding'; })()`, 'A sees busy', 20000);
    ok('their sealed status reaches friends (busy · "raiding")', true);
    await S(B, `.shown('online', '')`);

    // B on a public page: A sees which, and can join it. (Fresh names,
    // a bundled seed page's name opens the seed, which never syncs.)
    await B.openPage('bobs-room');
    const bLocal = await B.eval('__lit.doc.id');
    await until(B, `!!__lit.network().rosterOf(${js(bLocal)})`, 'bobs-room roster', 60000);
    const room = await B.eval(`__lit.network().rosterOf(${js(bLocal)})`);
    await B.eval(`__lit.network().access('read')`, true);
    await until(A, `__lit.social().presence(${js(pb)}).st?.page?.name === 'bobs-room'`, 'A sees bobs-room', 20000);
    ok('friends see the public page you are on', true);
    await until(A, so(`.activity().some((a) => a.person === ${js(pb)} && /is on bobs-room/.test(a.text))`), 'activity: B on bobs-room', 15000);
    ok('…and it lands in their activity feed', true);
    await S(B, `.lfg('2 more for pong')`);
    await until(A, so(`.lookingForGroup().includes(${js(pb)})`), 'A sees B looking', 20000);
    ok('looking for a group shows to friends', true);
    await S(B, `.lfg('')`);
    await A.eval(`__lit.social().joinPage(${js(room)}, 'bobs-room')`, true);
    await until(A, `__lit.doc && __lit.doc.name() === 'bobs-room'`, 'A on bobs-room', 30000);
    ok("joining a friend's page", true);
    await until(B, so(`.recent().some((r) => r.person === ${js(pa)})`), 'recent on B', 30000);
    ok('people you were live with land in recent', true);

    // ── a note from the Messages tab ──
    const history = 'Earlier in the conversation.\n'.repeat(20).trim();
    await S(B, `.sendNote(${js(pa)}, ${js(history)})`);
    await S(B, `.sendNote(${js(pa)}, 'hello from Messages')`);
    await until(A, so(`.noteConversations().some((n) => n.person === ${js(pb)})`), 'A has a note conversation with B');
    await S(A, `.open({ tab: 'chats' })`);
    await until(A, `document.querySelector('.guide .messages button.person')`, 'Messages shows the note conversation');
    await A.clickEl('.guide .messages button.person');
    const note = '.guide textarea[placeholder^="note to "]';
    await until(A, `(() => {
        const chain = document.querySelector('.guide .notechain');
        return chain && chain.scrollHeight > chain.clientHeight + 24;
    })()`, 'note history overflows the panel');
    await A.clickEl(note);
    await A.type('First line');
    await A.key('Enter', { modifiers: 8 }); // Shift
    await A.type('second line');
    const draft = 'First line\nsecond line';
    ok('Shift+Enter inserts a newline without sending', (await A.eval(`document.querySelector(${js(note)}).value`)) === draft);
    await A.eval(`window.addEventListener('keydown', (event) => {
        window.noteImeKey = [event.key, event.keyCode, event.isComposing, event.defaultPrevented];
    }, { once: true })`);
    await A.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Enter', windowsVirtualKeyCode: 229 });
    await A.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', windowsVirtualKeyCode: 229 });
    const imeKey = await A.eval('window.noteImeKey');
    ok('Safari-style IME Enter is not canceled', js(imeKey) === js(['Enter', 229, false, false]), js(imeKey));
    await A.key('Enter');
    await until(B, so(`.noteChain(${js(pa)}).some((n) => n.text === ${js(draft)} && !n.mine)`), 'Enter sends the note to B');
    ok('Enter sends the note from Messages', true);
    await until(A, `(() => {
        const chain = document.querySelector('.guide .notechain');
        const newest = chain?.querySelector('.note:last-child');
        return newest?.textContent.endsWith(${js(draft)})
            && newest.getBoundingClientRect().bottom <= chain.getBoundingClientRect().bottom + 1;
    })()`, 'the sent note is visible at the end of the overflowing history');
    ok('Enter scrolls the sender to the new note', true);
    const letterButton = '.guide button[aria-label="write a letter"]';
    const letter = '.guide section[aria-label="Write a letter"]';
    await A.clickEl(letterButton);
    await A.clickEl(letter + ' .cancel');
    await until(A, `document.activeElement?.matches(${js(letterButton)})`, 'Cancel returns focus to the envelope');
    await A.clickEl(letterButton);
    await A.type('The garden');
    await A.clickEl(letter + ' textarea');
    await A.type('Dear friend,');
    await A.key('Enter');
    await A.key('Enter');
    await A.type('See you on Saturday.');
    await until(A, `document.querySelector(${js(letter + ' textarea')})?.value === ${js('Dear friend,\n\nSee you on Saturday.')}`, 'Enter adds paragraphs instead of sending');
    await A.clickEl(letter + ' .send');
    await until(B, so(`.noteChain(${js(pa)}).some((n) => n.text === ${js('Letter: The garden\n\nDear friend,\n\nSee you on Saturday.')} && !n.mine)`), 'letter arrives as a Nina note with its heading and paragraphs');
    // r[verify social.note.picture]
    await shot(A, 'picture-composer-empty');
    await A.send('Page.setInterceptFileChooserDialog', { enabled: true });
    const chooser = A.waitEvent('Page.fileChooserOpened');
    await A.clickEl('.guide button[aria-label="Attach picture"]');
    const { params: { backendNodeId } } = await chooser;
    const picturePath = fileURLToPath(new URL('../public/icon-192.png', import.meta.url));
    await A.send('DOM.setFileInputFiles', { backendNodeId, files: [picturePath] });
    await A.send('Page.setInterceptFileChooserDialog', { enabled: false });
    const decoded = (selector) => `document.querySelector(${js(selector)})?.naturalWidth === 192`;
    await until(A, decoded('.guide img[alt="Attachment preview"]'), 'picture preview decodes');
    await shot(A, 'picture-preview');
    await A.clickEl('.guide button[aria-label="Send message"]');
    await until(A, decoded('.guide .note.mine img'), 'sender sees the sent picture');
    await S(B, `.open({ person: ${js(pa)} })`);
    await until(B, decoded('.guide .note:not(.mine) img'), 'recipient sees the received picture');
    await B.eval(`document.querySelector('.guide .note:not(.mine) img').scrollIntoView({ block: 'nearest' })`);
    await shot(B, 'picture-received');
    ok('a picture-only note renders in both Messages profiles', true);
    await S(B, '.open(null)');
    await S(A, '.open(null)');

    // ── a direct chat ──
    const dm = await S(A, `.dm(${js(pb)})`);
    await S(A, `.send(${js(dm)}, 'hello bob')`);
    await until(B, so(`.messages(${js(dm)}).some((m) => m.text === 'hello bob' && m.person === ${js(pa)})`), 'B gets the DM', 30000);
    ok('a direct message arrives, signed by its sender', true);
    const toastMsg = await S(B, `.toasts().some((t) => t.kind === 'msg' && /hello bob/.test(t.body ?? ''))`);
    ok('…with a toast', toastMsg);
    await S(B, `.send(${js(dm)}, 'hi alice')`);
    await until(A, so(`.messages(${js(dm)}).some((m) => m.text === 'hi alice' && !m.mine)`), 'A gets the reply', 30000);
    ok('the reply comes back on the same thread', true);

    // ── C becomes a friend too ──
    await S(C, `.add('@alice')`);
    await until(A, so(`.toasts().some((t) => t.kind === 'request' && t.person === ${js(pc)})`), 'A gets C request');
    await S(A, `.actOn('request', 'accept')`);
    await until(C, so(`.state(${js(pa)}) === 'friend'`), 'C friends with A');
    await until(C, so(`.presence(${js(pa)}).online`), 'C sees A online', 20000);
    ok('a second friendship, the other way round', true);

    // ── a party: voice that follows you between pages ──
    await A.eval(`__lit.net().voiceMode('open')`, true);
    const party = await S(A, `.startParty([${js(pb)}])`);
    await until(A, `!!__lit.net().media().calling`, 'A party voice up', 20000);
    await until(B, so(`.toasts().some((t) => t.kind === 'invite' && /party/.test(t.title))`), 'B party invite', 30000);
    await S(B, `.actOn('invite', 'join party')`);
    await until(B, so(`.party === ${js(party)}`), 'B in the party', 20000);
    // Different pages: B leaves bobs-room for a page of its own.
    await B.openPage('bobs-den');
    await until(B, `__lit.net().media().peers.some((p) => p.key === ${js(da)} && p.audioChunks > 25)`, 'B hears A in the party', 45000);
    ok("party voice flows while they're on different pages", true);
    const c0 = await B.eval(`__lit.net().media().peers.find((p) => p.key === ${js(da)}).audioChunks`);
    await B.openPage('bobs-attic');
    await elapse(2500, 'B moved again');
    const c1 = await B.eval(`__lit.net().media().peers.find((p) => p.key === ${js(da)})?.audioChunks ?? 0`);
    ok('…and keeps flowing across navigation', c1 > c0 + 25, `${c0}→${c1}`);
    await until(A, so(`.partyMembers().filter((m) => m.here).length === 2`), 'A sees 2 in party', 20000);
    ok('the party lists who is in it', true);

    // A calls C into the party: it rings.
    await S(A, `.call(${js(pc)})`);
    await until(C, so(`.toasts().some((t) => t.kind === 'ring')`), 'C rings', 30000);
    ok('a call rings', true);
    await shot(C, 'ring');
    await S(C, `.actOn('ring', 'answer')`);
    await until(C, so(`.party === ${js(party)}`), 'C in the party', 20000);
    await until(C, `__lit.net().media().peers.some((p) => p.key === ${js(da)} && p.audioChunks > 25)`, 'C hears A', 45000);
    ok('answering joins the party and its voice', true);
    await until(A, so(`.partyMembers().filter((m) => m.here).length === 3`), 'three in party', 30000);
    ok('three in the party', true);
    await A.eval(so(`.open({ tab: 'party' })`));
    await shot(A, 'party');
    await A.eval(so(`.open({})`));
    await shot(A, 'friends');
    await A.eval(so(`.open({ thread: ${js(dm)} })`));
    await shot(A, 'chat');
    await A.eval(so(`.open({ person: ${js(pb)} })`));
    await shot(A, 'profile');
    const favorite = '.guide button[aria-label="favorite"]';
    await until(A, `!!document.querySelector('${favorite}[aria-pressed="false"] svg[fill="none"]')`, 'outline favorite icon');
    await A.clickEl(favorite);
    await until(A, `!!document.querySelector('${favorite}[aria-pressed="true"] svg[fill="currentColor"]')`, 'filled favorite icon');
    await A.clickEl(favorite);
    await until(A, `!!document.querySelector('${favorite}[aria-pressed="false"] svg[fill="none"]')`, 'favorite icon returns to outline');
    await A.eval(so(`.open(null)`));

    // Party chat is the party's thread.
    await S(C, `.send(${js(party)}, 'gg')`);
    await until(B, so(`.messages(${js(party)}).some((m) => m.text === 'gg' && m.person === ${js(pc)})`), 'party chat on B', 30000);
    ok('party chat reaches everyone in it', true);

    // B leaves: A stops hearing B's tile.
    await S(B, `.leaveParty()`);
    await until(A, so(`.partyMembers().filter((m) => m.here).length === 2`), 'B left', 30000);
    await until(A, `!__lit.net().media().peers.some((p) => p.key === ${js(db)})`, "B's voice gone", 30000);
    ok('leaving the party drops your voice from it', true);

    // ── unfriend: the host ends the sub at once ──
    await until(C, so(`.presence(${js(pa)}).online`), 'C still sees A', 15000);
    await S(A, `.unfriend(${js(pc)})`);
    await until(C, so(`.state(${js(pa)}) !== 'friend'`), 'C no longer friends', 30000);
    await until(C, `!__lit.social().presence(${js(pa)}).online`, 'C stops seeing A', 30000);
    ok('unfriending ends their view of you', true);

    // ── block: no notes, no messages, no presence ──
    await S(B, `.block(${js(pa)})`);
    await S(A, `.send(${js(dm)}, 'are you there')`).catch(() => {});
    await elapse(4000, 'a blocked message would have landed');
    const leaked = await S(B, `.messages(${js(dm)}).some((m) => m.text === 'are you there')`);
    ok("a blocked person's messages don't show", !leaked);
    const seesA = await S(B, `.presence(${js(pa)}).online`);
    await elapse(14000, 'presence ages out');
    const seesA2 = await S(B, `.presence(${js(pa)}).online`);
    ok('…nor their presence', !seesA2, `before ${seesA}, after ${seesA2}`);
    const rep = await S(B, `.report(${js(pa)}, 'spam')`).then(() => '', (e) => String(e));
    ok('a report goes to the host', !rep, rep);
} catch (e) {
    ok('run', false, String(e).slice(0, 500));
    for (const [n, d] of [['A', A], ['B', B], ['C', C]]) {
        const st = await d.eval(`JSON.stringify({ friends: __lit.social().friends(), doc: __lit.doc?.id, inOrder: __lit.shelf.order.includes(__lit.doc?.id), party: __lit.social().party, toasts: __lit.social().toasts(), status: __lit.status })`, true).catch((e) => String(e));
        console.log(`  [${n}] ${String(st).slice(0, 1500)}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 8)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
process.exit(0);
