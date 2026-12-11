// 🚪/one-page-one-link, browser bot path: the contract's whole
// acceptance through `agentOp` on two bodies. Alice births a page —
// roster at birth, receipts never `shadow`, a bare roster hex
// resolves to the held doc, an unnamed write refuses naming the fix
// (stage 4b), an unresolvable `page` refuses. Beth reads
// through the public link, her write is refused with "request
// access", one grant fixes it, and her copy is a new roster she
// owns.
//
//     node e2e/one_link_try.js
//
// r[verify sync.one-local] r[verify sync.one-address] r[verify sync.explicit-page]
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and current wasm packages (npm run wasm, wasm:lite:dev).
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
const dA = await Driver.launch();
const dB = await Driver.launch();

const issue = (d, op, args) =>
    d.eval(
        `__lit.agentOp(${JSON.stringify(op)}, ${JSON.stringify(args)})
            .then((r) => ({ ok: true, ...(r ?? {}) }))
            .catch((e) => ({ ok: false, error: String(e?.message ?? e) }))`,
        true,
    );

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${detail ? ` — ${detail}` : ''}`);
    if (!cond) fails++;
};

const oneLocalPerRoster = (sync) => {
    const byRoster = {};
    for (const row of sync?.sync ?? []) {
        if (!row.roster) continue;
        if (byRoster[row.roster]) return `roster ${row.roster} holds ${byRoster[row.roster]} and ${row.local}`;
        byRoster[row.roster] = row.local;
    }
    return null;
};

try {
    await dA.boot(url);
    await dB.boot(url);
    await dA.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'alice linked' });
    await dB.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'beth linked' });

    const whoA = await issue(dA, 'self', { op: 'status' });
    if (!whoA.person) {
        const mk = await issue(dA, 'self', { op: 'become', name: 'ol-alice' });
        check('alice become', !!mk.person, mk.error ?? mk.person);
    }
    const whoB = await issue(dB, 'self', { op: 'status' });
    if (!whoB.person) {
        const mk = await issue(dB, 'self', { op: 'become', name: 'ol-beth' });
        check('beth become', !!mk.person, mk.error ?? mk.person);
    }
    const personA = (await issue(dA, 'self', { op: 'status' })).person;
    const personB = (await issue(dB, 'self', { op: 'status' })).person;
    // The person-hex form skips handle registration lag: wireLookup
    // takes a 64-hex namespace straight to `names(person)`.
    const alicePage = `@${personA}/ol-a`;

    // Birth: the roster is there at once, the receipt never shadows.
    const c = await issue(dA, 'create', { name: 'ol-a' });
    check('create ok', c.ok === true, JSON.stringify(c));
    const R = c.roster;
    const LA = c.local;
    check('roster at birth', typeof R === 'string' && R.length > 0, JSON.stringify(c));
    check('create receipt unshadowed', c.shadow === false, JSON.stringify(c));
    check('create says just you', c.visible_to === 'just you', c.visible_to);

    // One address: the bare roster hex lands on the same held doc,
    // and it minted no page named after the id.
    const g = await issue(dA, 'goto', { name: R });
    check('hex goto lands', g.ok === true && g.id === LA, JSON.stringify(g));
    const pg = await issue(dA, 'pages', {});
    const pageRows = Object.values(pg).filter((p) => p && typeof p === 'object' && typeof p.name === 'string');
    check('no hex-named page', !pageRows.some((p) => p.name === R), JSON.stringify(pageRows.map((p) => p.name)));

    // Explicit page: a named write lands unmarked; an implicit one
    // refuses with the fix named; an unresolvable page refuses.
    const ins = await issue(dA, 'insert', { page: 'ol-a', kind: 'md', text: 'alice one' });
    check('named insert ok', ins.ok === true, ins.error ?? JSON.stringify(ins));
    check('named insert unshadowed', ins.shadow === false, JSON.stringify(ins));
    check('named insert not deprecated', ins.deprecated === undefined, JSON.stringify(ins));
    const imp = await issue(dA, 'insert', { kind: 'md', text: 'alice two' });
    check('implicit insert refuses', imp.ok === false, JSON.stringify(imp));
    check('refusal names the fix', imp.error?.startsWith('name the page: page: "@owner/name"'), imp.error ?? 'no error');
    const miss = await issue(dA, 'insert', { page: 'ol-no-such', kind: 'md', text: 'x' });
    check('bad page refuses', miss.ok === false, miss.error ?? 'landed');

    // One local per roster on alice: every roster sync knows has one
    // local, and ol-a's is the owned one, never a library mirror.
    const syncA = await issue(dA, 'self', { op: 'sync' });
    const dupA = oneLocalPerRoster(syncA);
    check('alice: one local per roster', dupA === null, dupA ?? '');
    const rowA = (syncA.sync ?? []).find((r) => R.startsWith(r.roster));
    check('alice holds ol-a local', rowA?.local === LA && !String(rowA?.local).startsWith('library-'), JSON.stringify(rowA));

    // Public-read so beth's mirror can pull ops; publish so the
    // @handle/name address resolves to the roster. Her write is still
    // refused until the grant.
    const acc = await issue(dA, 'access', { page: 'ol-a', anyone: 'view' });
    check('alice opens read link', acc.ok === true, acc.error ?? JSON.stringify(acc));
    const pub = await issue(dA, 'share', { op: 'publish', page: 'ol-a' });
    check('alice publishes ol-a', pub.ok === true && pub.published === true, pub.error ?? JSON.stringify(pub));

    const gB = await issue(dB, 'goto', { name: alicePage });
    check('beth lands on ol-a', gB.ok === true, gB.error ?? JSON.stringify(gB));
    check('beth reads the page', typeof gB.visible_to === 'string', JSON.stringify(gB));

    const wB = await issue(dB, 'insert', { page: alicePage, kind: 'md', text: 'beth denied' });
    check('beth write refused', wB.ok === false && /request access/.test(wB.error ?? ''), wB.error ?? JSON.stringify(wB));

    const req = await issue(dB, 'request', { page: alicePage });
    check('request access asks', req.ok === true && req.roster === R, JSON.stringify(req));

    const gr = await issue(dA, 'share', { op: 'share', with: personB, role: 'write' });
    check('alice grants beth', gr.ok === true, gr.error ?? JSON.stringify(gr));

    // The grant propagates through the keeper; retry the write.
    let wB2 = null;
    for (let i = 0; i < 20; i++) {
        wB2 = await issue(dB, 'insert', { page: alicePage, kind: 'md', text: 'beth was here' });
        if (wB2.ok) break;
        await new Promise((r) => setTimeout(r, 1500));
    }
    check('grant fixes the write', wB2?.ok === true, wB2?.error ?? JSON.stringify(wB2));
    check('beth write unshadowed', wB2?.shadow === false, JSON.stringify(wB2));

    // Beth's edit reaches alice — the live both-edit half. The lite
    // wasm build runs the push loop at ~20× cost, so the window is
    // wide; the check is the fact, not the pace.
    let seen = false;
    for (let i = 0; i < 40 && !seen; i++) {
        const rd = await issue(dA, 'read', { page: 'ol-a' });
        seen =
            (rd.cards ?? []).some((c) => /beth was here/.test(c.text ?? '')) ||
            /beth was here/.test(rd.own ?? '');
        if (!seen) await new Promise((r) => setTimeout(r, 2000));
    }
    check('beth edit reaches alice', seen);

    // Make a copy: a new roster beth owns, not a fork of alice's.
    const cp = await issue(dB, 'copy', { page: alicePage, name: 'ol-bcopy' });
    check('copy ok', cp.ok === true && cp.roster !== R, JSON.stringify(cp));
    check('copy owned by beth', cp.visible_to === 'just you', cp.visible_to);

    const syncB = await issue(dB, 'self', { op: 'sync' });
    const dupB = oneLocalPerRoster(syncB);
    check('beth: one local per roster', dupB === null, dupB ?? '');
} finally {
    await dA.close();
    await dB.close();
    await closeVite();
    keeper.stop();
}

console.log(fails ? `\n${fails} FAIL` : '\nall ok');
process.exit(fails ? 1 : 0);
