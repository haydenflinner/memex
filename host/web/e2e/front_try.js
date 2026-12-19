// The front door: `keeper keycard` prints the keeper person's keycard ticket;
// the operator opens it, becomes that person, and publishes a public
// page, and a fresh visitor, with no person at all, finds it in the
// host's catalog and reads it.
//
//     node e2e/front_try.js
import { spawnSync } from 'node:child_process';
import { keeperBin } from './relay.js';
import { startNet } from './livenet.js';

const net = await startNet();
const [E, F] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
// `&yard` is the visit word — a bare `?library` boot mounts your own
// desk and never lists the host's catalog.
const visit = net.url.replace('&home', '&yard');

try {
    const out = spawnSync(keeperBin, ['keycard', '--dir', net.keeper.dir, '--app', 'http://x/'], { encoding: 'utf8' });
    const frag = out.stdout.trim().slice(out.stdout.indexOf('#'));
    ok('keeper keycard prints a keycard ticket', frag.startsWith('#t=keycard.'), out.stdout + out.stderr);
    const keeperPerson = JSON.parse(Buffer.from(frag.slice('#t=keycard.'.length), 'base64url').toString()).r;

    // The operator: the keycard makes this browser the keeper's person.
    await E.boot(net.url + frag);
    // r[verify app.share.ticket-ask-inline]
    // A keycard link asks first, in the ask stack, not a confirm() box.
    await E.waitFor(`!!document.querySelector('.ticketask')`, { timeout: 60000, label: 'the keycard link asks' });
    await E.clickQuery(`[...document.querySelectorAll('.ticketask button')].find((b) => b.textContent.trim() === 'Go on')`);
    await E.waitFor(`__lit.network().connected && __lit.network().person === ${JSON.stringify(keeperPerson)}`, {
        timeout: 120000,
        label: "E is the keeper's person",
    });
    ok("the keycard makes the operator's browser the keeper's person", true);
    await E.openPage('front-door');
    await E.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn welcome() { "front door" }'); __lit.syncCards()`, true);
    const local = await E.eval('__lit.doc.id');
    await E.waitFor(`!!__lit.network().rosterOf(${JSON.stringify(local)})`, { timeout: 60000, label: 'front-door syncs' });
    await E.eval(`__lit.network().setListed(true)`, true);
    await E.eval(`__lit.network().access('read')`, true);
    ok('the operator makes it public', true);

    // A visitor: no person, no ticket, just the host's catalog.
    await F.boot(visit);
    await F.waitFor(`__lit.network().connected && __lit.pages.some((p) => p.name === 'front-door')`, {
        timeout: 120000,
        label: 'front-door in the catalog',
    });
    ok("the front door lists in a visitor's catalog", true);
    await F.openPage('front-door');
    await F.waitFor(`__lit.cards.some((c) => c.text && c.text.includes('front door'))`, { timeout: 60000, label: 'visitor reads it' });
    ok('a visitor with no person reads it', !(await F.eval('__lit.network().person')));

    // Open to everyone's pen: the visitor's first edit makes it a person
    // (no join step) and the edit reaches the operator.
    await E.eval(`__lit.network().access('write')`, true);
    await F.waitFor(`__lit.network().view(__lit.network().rosterOf(__lit.doc.id))?.access === 'write'`, { timeout: 30000, label: 'the visitor sees it open' });
    await F.eval(`__lit.doc.addCard(40, 200, 400, 'code', 'fn visitor_wrote() { 1 }'); __lit.syncCards()`, true);
    await F.waitFor(`!!__lit.network().person`, { timeout: 60000, label: 'the visitor becomes a person' });
    ok("a visitor's edit to an open page makes it a person", true);
    await E.waitFor(`__lit.cards.some((c) => c.text && c.text.includes('visitor_wrote'))`, { timeout: 60000, label: "the visitor's edit reaches the operator" });
    ok("the visitor's edit reaches the operator", true);
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const [n, d] of [['E', E], ['F', F]]) {
        console.log(`[${n}] ` + (await d.eval(`JSON.stringify({ status: __lit.status, person: __lit.network().person, doc: __lit.doc?.id, roster: __lit.network().rosterOf(__lit.doc?.id), role: __lit.network().role(__lit.network().rosterOf(__lit.doc?.id)), live: __lit.net().peers, cards: __lit.cards.map((c) => (c.text || '').slice(0, 24)) })`).catch(String)));
        console.log(`[${n}] peers ` + JSON.stringify(await d.eval('__lit.network().peers()', true).catch(String)));
        console.log(`[${n}] net ` + JSON.stringify(await d.eval('__lit.network().debug()').catch(String)));
        for (const l of (d.consoleAll ?? []).filter((l) => !l.startsWith('[rtc]')).slice(-15)) console.log(`[${n}]   ${l}`);
        for (const l of (d.consoleErrors ?? []).slice(-5)) console.log(`[${n}] ! ${l}`);
    }
} finally {
    await net.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
