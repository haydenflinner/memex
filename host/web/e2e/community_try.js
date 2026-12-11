// Communities end to end (communities.ts, messages.ts): three browsers on
// a real keeper. Alice founds a community; Bob and Carol join by invite;
// #general carries messages, replies, reactions, edits, deletes and a
// mention; Bob becomes a moderator and deletes Carol's spam (Carol can't
// delete Alice's); an announcement channel is read-only for members;
// typing shows; Carol is banned and can't come back through an invite;
// Bob leaves, and the last admin can't.
//
//     node e2e/community_try.js
import { startNet } from './livenet.js';

const net = await startNet();
const [A, B, C] = await net.browsers(3);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const co = (expr) => `__lit.communities()${expr}`;
const X = (d, expr, ms) => d.eval(co(expr), true, ms);
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const msgs = (d, r) => X(d, `.messages(${js(r)})`);
const sees = (d, r, pred, label, timeout = 30000) =>
    until(d, `(async () => { await __lit.communities().load(${js(r)}); return __lit.communities().messages(${js(r)}).some(${pred}); })()`, label, timeout);

try {
    for (const d of [A, B, C]) await d.boot(net.url);
    for (const d of [A, B, C]) await until(d, `__lit.network().connected`, 'linked', 120000);
    for (const [d, n] of [[A, 'alice'], [B, 'bob'], [C, 'carol']]) {
        await d.eval(`__lit.network().create(${js(n)})`, true);
        if (await d.eval(`__lit.network().claim(${js(n)})`, true)) throw new Error(`claim ${n}`);
    }
    for (const d of [A, B, C]) await until(d, `__lit.social().ready`, 'social', 60000);
    const [pb, pc] = await Promise.all([B, C].map((d) => d.eval(`__lit.network().person`)));

    // ── found it, invite in ──
    const group = await X(A, `.create('Makers')`, 90000);
    const list = await X(A, `.list()`);
    const general = list[0]?.channels.find((c) => c.name === 'general')?.roster;
    ok('a new community comes with #general and you as admin', list[0]?.role === 'admin' && !!general, js(list));
    const link = await X(A, `.invite(${js(group)}, { uses: 3, hours: 24 })`);
    ok('an invite link', /#t=join\./.test(link ?? ''), link);
    for (const d of [B, C]) {
        await X(d, `.join(${js(link)})`, 90000);
        await until(d, co(`.list().some((c) => c.group === ${js(group)} && c.channels.some((ch) => ch.name === 'general'))`), 'joined + channels', 60000);
    }
    ok('both join by the invite and see the channels', true);
    await until(A, co(`.members(${js(group)}).length === 3`), 'three members', 30000);
    ok('the member list has all three', true);

    // ── a conversation ──
    await X(A, `.send(${js(general)}, 'welcome @bob!')`);
    await sees(B, general, `(m) => m.text === 'welcome @bob!'`, 'bob gets it');
    const bm = (await msgs(B, general)).find((m) => m.text === 'welcome @bob!');
    ok('a message arrives', !!bm);
    ok('…with bob resolved as its mention', bm?.mentions?.includes(pb), js(bm));
    const un = await X(B, `.unread(${js(general)})`);
    ok('it counts as an unread mention for bob', un?.n >= 1 && un?.mention === true, js(un));
    await X(B, `.send(${js(general)}, 'thanks!', ${js(bm.key)})`);
    await sees(A, general, `(m) => m.text === 'thanks!' && m.re === ${js(bm.key)}`, 'reply on A');
    ok('a reply points at the message it answers', true);
    await X(C, `.load(${js(general)})`);
    await X(C, `.react(${js(general)}, ${js(bm.key)}, '🎉', true)`);
    await sees(A, general, `(m) => m.key === ${js(bm.key)} && (m.reactions['🎉'] ?? []).includes(${js(pc)})`, 'reaction on A');
    ok('a reaction lands, attributed', true);
    await X(A, `.edit(${js(general)}, ${js(bm.key)}, 'welcome @bob and @carol!')`);
    await sees(B, general, `(m) => m.key === ${js(bm.key)} && m.edited && m.text.includes('@carol')`, 'edit on B');
    ok('an edit shows as edited', true);
    const thanks = (await msgs(A, general)).find((m) => m.text === 'thanks!');
    await X(B, `.del(${js(general)}, ${js(thanks.key)})`);
    await sees(A, general, `(m) => m.key === ${js(thanks.key)} && !!m.deleted && m.text === ''`, 'delete on A');
    ok('the author deletes their own', true);

    // ── typing ──
    await A.eval(co(`.open(${js(general)}, 'general')`), true);
    await X(B, `.typing(${js(general)})`);
    await until(A, co(`.typers(${js(general)}).includes(${js(pb)})`), 'A sees bob typing', 15000);
    ok('typing shows', true);
    if (process.env.COMMUNITY_SHOT) {
        // COMMUNITY_SHOT=<prefix>: the drawer and the docked channel chat.
        const { writeFileSync } = await import('node:fs');
        const shot = async (name) => {
            await new Promise((r) => setTimeout(r, 1200));
            const png = await A.send('Page.captureScreenshot', { format: 'png' });
            writeFileSync(`${process.env.COMMUNITY_SHOT}-${name}.png`, Buffer.from(png.data, 'base64'));
        };
        await shot('channel');
        await A.eval(`__lit.socialOpen = null; document.querySelector('[title="communities"]')?.click()`);
        await shot('drawer');
        await A.eval(`document.querySelector('[title="communities"]')?.click()`);
    }

    // ── moderation ──
    await X(C, `.send(${js(general)}, 'BUY CHEAP STUFF')`);
    await sees(B, general, `(m) => m.text === 'BUY CHEAP STUFF'`, 'spam on B');
    await X(A, `.setRole(${js(group)}, ${js(pb)}, 'mod')`, 90000);
    await until(B, `(async () => { await __lit.communities().list(); return __lit.communities().members(${js(group)}).some((m) => m.person === ${js(pb)} && m.role === 'mod'); })()`, 'bob is a mod', 30000);
    ok('the founder makes bob a moderator', true);
    const spam = (await msgs(B, general)).find((m) => m.text === 'BUY CHEAP STUFF');
    // B needs the moderators group roster to sign through it.
    await until(B, co(`.role(${js(general)}) === 'admin'`), 'bob admin through mods', 30000);
    await X(B, `.del(${js(general)}, ${js(spam.key)})`);
    await sees(A, general, `(m) => m.key === ${js(spam.key)} && m.deleted && m.deleted.by === ${js(pb)}`, 'mod delete on A');
    ok("a moderator deletes someone else's message", true);
    const welcome = (await msgs(C, general)).find((m) => m.key === bm.key);
    await X(C, `.del(${js(general)}, ${js(welcome.key)})`);
    await new Promise((r) => setTimeout(r, 3000));
    const stillThere = (await (async () => { await X(A, `.load(${js(general)})`); return msgs(A, general); })()).find((m) => m.key === bm.key);
    ok("a member can't delete someone else's message", stillThere && !stillThere.deleted, js(stillThere));

    // ── announcements ──
    const ann = await X(A, `.addChannel(${js(group)}, 'announcements', { ro: true })`, 90000);
    await until(C, co(`.list().some((c) => c.channels.some((ch) => ch.name === 'announcements'))`), 'C sees #announcements', 30000);
    const post = await C.eval(co(`.send(${js(ann)}, 'can I post?')`), true).then(() => 'posted', (e) => String(e));
    ok('members read an announcement channel but can’t post', /read here but not post/.test(post), post);
    await X(A, `.send(${js(ann)}, 'release day')`);
    await sees(C, ann, `(m) => m.text === 'release day'`, 'C reads the announcement');
    ok('…and read what admins post there', true);

    // ── ban ──
    await X(A, `.kick(${js(group)}, ${js(pc)}, true)`, 120000);
    await until(C, co(`.role(${js(general)}) === ''`), 'C loses #general', 30000);
    ok('a banned member loses the channels', true);
    const again = await X(A, `.invite(${js(group)}, { uses: 5 })`);
    const rejoin = await C.eval(co(`.join(${js(again)})`), true, 60000).then(() => 'joined', (e) => String(e));
    const cRole = await X(C, `.role(${js(group)})`);
    ok("…and can't come back through a new invite", cRole === '', `${rejoin} role=${cRole}`);

    // ── leave ──
    const lone = await A.eval(co(`.leave(${js(group)})`), true).then(() => 'left', (e) => String(e));
    ok("the last admin can't leave", /someone else an admin/.test(lone), lone);
    await X(B, `.leave(${js(group)})`, 90000);
    await until(B, co(`.role(${js(general)}) === ''`), 'B loses #general', 30000);
    await until(A, `(async () => { await __lit.communities().list(); return __lit.communities().members(${js(group)}).length === 1; })()`, 'B off the member list', 30000);
    ok('a member who leaves loses the channels and drops off the list', true);
} catch (e) {
    ok('run', false, String(e).slice(0, 600));
    for (const [n, d] of [['A', A], ['B', B], ['C', C]]) {
        const s = await d.eval(`JSON.stringify({ status: __lit.status, list: __lit.communities().list() })`, true).catch((e) => String(e));
        console.log(`  [${n}] ${String(s).slice(0, 900)}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 6)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
