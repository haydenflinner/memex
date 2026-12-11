// Composition by reference: one host page carries still and live portals
// to a permissioned dispatch page. The owner resolves them; a writer on
// the host page who lacks the dispatch roster does not. The roster id is
// deliberately visible in the portal card, so the probe proves that the
// identifier itself is not a read capability and that no author-side
// pixels fill the guest's unresolved reference.
//
// r[verify comp.reference.closed]
//
//   LITERATE_E2E_SHELL=1 LIT_WASM_REBUILD=0 node e2e/compref_try.js
//
// Needs host/target/debug/literate-keeper, deps/iroh/target/debug/iroh-relay
// and current wasm packages.
import { mkdtempSync, writeFileSync, rmSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const scratch = mkdtempSync(join(tmpdir(), 'compref-'));
const shotDir = process.env.COMP_REF_SHOTS ? resolve(process.env.COMP_REF_SHOTS) : scratch;
mkdirSync(shotDir, { recursive: true });
const browsers = [];
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
async function until(fn, ms, label) {
    const t0 = Date.now();
    for (;;) {
        const v = await fn().catch(() => null);
        if (v) return v;
        if (Date.now() - t0 > ms) throw new Error(`timed out after ${ms} ms: ${label}`);
        await sleep(300);
    }
}
const b64u = (s) => Buffer.from(s, 'utf8').toString('base64url');
const closeDriver = (b) => (b ? Promise.race([b.close().catch(() => {}), sleep(5000)]) : Promise.resolve());
const inviteMachine = (text) => JSON.parse(/```nina-agent-invite\s*([\s\S]*?)```/.exec(text)?.[1] ?? 'null');

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
console.log(`[compref] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
const { base: BASE, close: closeVite } = await serve();
const hostTicket = `host.${b64u(JSON.stringify({ k: 'host', h: keeper.id, a: keeper.ticket }))}`;
const url = `${BASE}?relay=${relay.url}&home#t=${hostTicket}`;

async function launch(label) {
    const b = await Driver.launch({ args: ['--window-size=1280,820'] });
    b.label = label;
    browsers.push(b);
    await b.boot(url);
    await b.waitFor('__lit.network().connected', { timeout: 120000, label: `${label} linked` });
    return b;
}

async function shot(b, file) {
    const s = await b.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false });
    writeFileSync(join(shotDir, file), Buffer.from(s.data, 'base64'));
}

const gameSrc = `use game;

while !game::quitting() {
    game::rect(50.0px, 40.0px, 180.0px, 90.0px, "#2244cc", "", 0.0px);
    game::text(50.0px, 160.0px, "PRIVATE LIVE DISPATCH", 24.0px, "#111111");
    game::yield_frame();
}
`;

let owner = null;
let guest = null;
try {
    owner = await launch('incident-owner');
    await owner.eval(`__lit.network().create('incident-owner')`, true);

    const targetName = 'incident/alpha dispatch';
    const hostName = 'incident/common map';
    await owner.openPage(targetName);
    await owner.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'dispatch roster exists' });
    const targetRoster = await owner.eval(`__lit.network().rosterOf(__lit.doc.id)`);
    await owner.eval(`(() => {
        const doc = __lit.doc;
        doc.page.upsertText('', 'PRIVATE DISPATCH ALPHA', 50, 42, 34, 0.1, 0.3, 0.9, 1);
        doc.addCard(50, 210, 560, 'prose', 'PRIVATE DISPATCH DETAIL: alpha crosses at the north gate. This sentence must never render in the guest portal.\\n');
        doc.addCard(50, 430, 620, 'code', ${JSON.stringify(gameSrc)});
        doc.dirty();
        doc.flush();
    })()`);
    await owner.waitForIdle();

    await owner.openPage(hostName);
    await owner.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'host roster exists' });
    const hostRoster = await owner.eval(`__lit.network().rosterOf(__lit.doc.id)`);
    const ids = await owner.eval(`(() => {
        const doc = __lit.doc;
        doc.addCard(40, 34, 620, 'prose', 'INCIDENT COMMON MAP\\nBoth portals below name the alpha dispatch by roster id. Reference composition means every viewer resolves that id with their own rights.\\n');
        const still = doc.addCard(40, 190, 420, 'portal', ${JSON.stringify(targetRoster + '\n')});
        doc.setCardRect(still, 40, 190, 420, 300);
        const live = doc.addCard(500, 190, 420, 'portal', ${JSON.stringify(targetRoster + '\nlive\n')});
        doc.setCardRect(live, 500, 190, 420, 300);
        doc.dirty();
        __lit.syncCards();
        doc.flush();
        return { still, live };
    })()`);
    ok('the owner composes still and live references to the dispatch', !!ids.still && !!ids.live);

    const invite = await owner.eval(`__lit.network().agentInvite()`, true, 70000);
    const machine = inviteMachine(invite);
    if (!machine) throw new Error('host invite had no machine block');
    guest = await launch('responder-without-dispatch');
    await guest.eval(`__lit.network().openTicket(${JSON.stringify(machine.link.ticket)})`, true, 70000);
    await until(async () => (await guest.eval(`__lit.network().role(${JSON.stringify(hostRoster)})`)) === 'write', 70000, 'guest holds write on the host map');
    await until(async () => await guest.eval(`!!__lit.doc && __lit.network().rosterOf(__lit.doc.id) === ${JSON.stringify(hostRoster)}`), 70000, 'guest opened the host map');

    await owner.openPage(hostName);
    await owner.waitFor(`__lit.portalBmp[${JSON.stringify(ids.still)}] instanceof ImageBitmap`, { timeout: 30000, label: 'owner still reference resolves' });
    await owner.waitFor(`__lit.livePortals.some(p => p.id === ${JSON.stringify(ids.live)} && p.slot !== null && p.frames > 2)`, { timeout: 30000, label: 'owner live reference resolves' });
    const ownerBmp = await owner.eval(`(() => {
        const bmp = __lit.portalBmp[${JSON.stringify(ids.still)}];
        if (!(bmp instanceof ImageBitmap)) return null;
        const c = document.createElement('canvas');
        c.width = bmp.width; c.height = bmp.height;
        const g = c.getContext('2d');
        g.drawImage(bmp, 0, 0);
        const d = g.getImageData(0, 0, c.width, c.height).data;
        let inked = 0;
        for (let i = 3; i < d.length; i += 4) if (d[i] > 0) inked++;
        return { w: bmp.width, h: bmp.height, inked };
    })()`);
    ok('the owner portal carries rendered dispatch pixels', !!ownerBmp && ownerBmp.inked > 100, JSON.stringify(ownerBmp));
    ok('the owner live portal runs the dispatch session', true);

    await guest.waitFor(`__lit.cards.some((c) => c.id === ${JSON.stringify(ids.still)}) && __lit.cards.some((c) => c.id === ${JSON.stringify(ids.live)})`, {
        timeout: 60000,
        label: 'portal cards replicate to guest',
    });
    await guest.waitFor(`Object.prototype.hasOwnProperty.call(__lit.portalBmp, ${JSON.stringify(ids.still)})`, {
        timeout: 30000,
        label: 'guest still reference attempted resolution',
    });
    await guest.waitFor(`__lit.livePortals.some(p => p.id === ${JSON.stringify(ids.live)} && p.err && p.err.includes('no page'))`, {
        timeout: 30000,
        label: 'guest live reference failed closed',
    });
    await elapse(2500, 'the guest negative check needs a sync and rebake window after resolution fails');

    const guestProbe = await guest.eval(`(() => ({
        still: (() => { const v = __lit.portalBmp[${JSON.stringify(ids.still)}]; return v instanceof ImageBitmap ? 'bitmap' : v === null ? 'null' : v === undefined ? 'undefined' : String(v); })(),
        live: (() => { const p = __lit.livePortals.find(p => p.id === ${JSON.stringify(ids.live)}); return p ? { id: p.id, slot: p.slot, frames: p.frames, dead: p.dead ?? null, err: p.err ?? null } : null; })(),
        role: __lit.network().role(${JSON.stringify(targetRoster)}) ?? null,
        privateInCards: __lit.cards.some((c) => (c.text ?? '').includes('PRIVATE DISPATCH DETAIL')),
        targetOnShelf: __lit.pages.some((p) => p.name === ${JSON.stringify(targetName)}),
    }))()`);
    ok('the guest still portal does not resolve to author or owner pixels', guestProbe.still === 'null', JSON.stringify(guestProbe));
    ok('the guest live portal fails closed rather than borrowing the session', !!guestProbe.live && guestProbe.live.slot === null && String(guestProbe.live.err).includes('no page'), JSON.stringify(guestProbe.live));
    ok('the guest receives no dispatch role, roster entry, or plaintext', !guestProbe.role && !guestProbe.privateInCards && !guestProbe.targetOnShelf, JSON.stringify(guestProbe));

    await owner.frames(3);
    await guest.frames(3);
    await shot(owner, 'compref-2026-12-03-owner-host.png');
    await shot(guest, 'compref-2026-12-03-guest-host.png');
    ok('browser evidence captures the divergent per-viewer rendering', true);

    // The page pointer by itself still carries no read power. This repeats
    // the mapdogfood negative inside the composition shape: the reference
    // is visible, and visibility is not authority.
    const pageTicket = `page.${b64u(JSON.stringify({ k: 'page', h: keeper.id, p: targetRoster, n: targetName }))}`;
    await guest.eval(`__lit.network().openTicket(${JSON.stringify(pageTicket)})`, true, 70000);
    await elapse(2500, 'a direct page-pointer negative check needs time for any mistaken serve to land');
    const afterDirect = await guest.eval(`(() => ({
        role: __lit.network().role(${JSON.stringify(targetRoster)}) ?? null,
        privateInCards: __lit.cards.some((c) => (c.text ?? '').includes('PRIVATE DISPATCH DETAIL')),
    }))()`);
    ok('the visible dispatch reference still does not authorize a direct read', !afterDirect.role && !afterDirect.privateInCards, JSON.stringify(afterDirect));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const b of browsers) {
        try {
            const dump = await b.eval(`(() => ({ page: __lit.doc?.name?.() ?? null, status: __lit.status, cards: (__lit.cards ?? []).filter((c) => (c.text ?? '').match(/portal|PRIVATE|INCIDENT/i)).map((c) => ({ id: c.id, kind: c.kind, text: (c.text ?? '').slice(0, 110) })), portals: __lit.portalBmp, live: __lit.livePortals }))()`);
            console.log(`[${b.label}] dump ` + JSON.stringify(dump));
        } catch (e) {
            console.log(`[${b.label}] dump failed: ${e}`);
        }
        for (const l of (b.consoleErrors ?? []).slice(-8)) console.log(`[${b.label}] ! ${l}`);
    }
    console.log('[keeper] ' + keeper.log().slice(-1800));
} finally {
    await Promise.all(browsers.map((b) => closeDriver(b)));
    await closeVite();
    keeper.stop();
    relay.stop();
    rmSync(scratch, { recursive: true, force: true });
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
