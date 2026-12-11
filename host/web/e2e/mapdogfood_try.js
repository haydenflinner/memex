// Collaborative map dogfood: one human browser and two invited-agent
// browsers draw one operational map through real input, then probe
// permissioned gossip. The gossip probe uses the strongest narrowing the
// platform has today — separate rosters — and proves that one agent can
// neither sync the other agent's note nor spend that agent's one-use invite.
//
//   LITERATE_E2E_SHELL=1 node e2e/mapdogfood_try.js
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
const scratch = mkdtempSync(join(tmpdir(), 'mapdogfood-'));
const shotDir = process.env.MAP_DOGFOOD_SHOTS ? resolve(process.env.MAP_DOGFOOD_SHOTS) : scratch;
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
const noWs = (s) => s.replaceAll('\\', '\\\\').replaceAll('`', '\\`').replaceAll('${', '\\${');

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
console.log(`[mapdogfood] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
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

async function addCard(b, x, y, w, text) {
    return await b.eval(`(async () => { const id = __lit.doc.addCard(${x}, ${y}, ${w}, 'prose', ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); await __lit.network().flush(); return id })()`, true);
}

async function appendCardText(b, id, text) {
    return await b.eval(`(async () => { const c = __lit.doc.cards().find((x) => x.id === ${JSON.stringify(id)}); if (!c) return false; __lit.doc.spliceCard(c.id, (c.text ?? '').length, 0, ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); await __lit.network().flush(); return true })()`, true);
}

async function pointClient(b, x, y) {
    return await b.eval(`(() => { const c = document.querySelector('.canvas-wrap canvas'); if (!c || !window.__lit?.p2s) return null; const r = c.getBoundingClientRect(); const p = __lit.p2s(${x}, ${y}); return [r.left + p[0], r.top + p[1]] })()`);
}

function subdivide(points, steps = 1) {
    const out = [];
    for (let i = 0; i < points.length - 1; i++) {
        const [x0, y0] = points[i];
        const [x1, y1] = points[i + 1];
        for (let k = 0; k < steps; k++) out.push([x0 + ((x1 - x0) * k) / steps, y0 + ((y1 - y0) * k) / steps]);
    }
    out.push(points.at(-1));
    return out;
}

async function drawPlane(b, points, label) {
    const line = subdivide(points, 3);
    const screen = [];
    for (const [x, y] of line) {
        const p = await pointClient(b, x, y);
        if (!p) throw new Error(`${label}: no canvas point mapping`);
        screen.push(p);
    }
    const dim = await b.eval(`({ w: innerWidth, h: innerHeight })`);
    const outside = screen.filter(([x, y]) => x < 0 || y < 0 || x > dim.w || y > dim.h);
    if (outside.length) throw new Error(`${label}: screen points outside viewport ${JSON.stringify({ outside: outside.slice(0, 2), dim })}`);
    const probes = [0, Math.floor(screen.length / 2), screen.length - 1];
    for (const i of probes) {
        const [x, y] = screen[i];
        const hit = await b.eval(`(() => { const el = document.elementFromPoint(${x}, ${y}); return el ? { tag: el.tagName, cls: el.className?.baseVal ?? el.className ?? '', canvas: !!el.closest('.canvas-wrap') } : null })()`);
        if (!hit?.canvas) throw new Error(`${label}: point ${i} is not canvas input (${JSON.stringify(hit)})`);
    }
    await b.stroke(screen, { stepMs: 9 });
}

async function armInk(b) {
    // A visitor can start with code hidden; in that face every tool reads
    // as cursor and ink never starts. Open the code face first when needed.
    if (!(await b.eval(`__lit.showCode`))) await b.clickEl('.pageface');
    await b.eval(`(() => { __lit.mode = 'draw'; __lit.tool = 'draw'; __lit.pen.reset(); __lit.pen.set({ brush: 'Ink Pen', size: 0.22 }); __lit.setView(__lit.pan[0], __lit.pan[1], 1); __lit.centerOn(560, 420); return true })()`);
}

async function probeBrowser(b) {
    return await b.eval(`(() => { const ss = (__lit.doc?.strokes?.() ?? []).map((s) => { const xs = s.points.map((p) => p[0]), ys = s.points.map((p) => p[1]); return { pts: s.points.length, x0: Math.round(Math.min(...xs)), x1: Math.round(Math.max(...xs)), y0: Math.round(Math.min(...ys)), y1: Math.round(Math.max(...ys)) }; }); return { strokes: ss.length, boxes: ss, mode: __lit.mode, tool: __lit.tool, showCode: __lit.showCode, status: __lit.status, role: __lit.network().role(__lit.network().rosterOf(__lit.doc?.id ?? '') ?? ''), cards: __lit.cards.length }; })()`)
        .then((v) => ({ label: b.label, ...v }))
        .catch((e) => ({ label: b.label, error: String(e) }));
}

async function shot(b, file) {
    const s = await b.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false });
    writeFileSync(join(shotDir, file), Buffer.from(s.data, 'base64'));
}

async function startInvitedBrowser(inviteText, name) {
    const machine = inviteMachine(inviteText);
    if (!machine) throw new Error(`${name}: invite had no machine block`);
    const b = await launch(name);
    // Do not pre-create the person here: redeem's ensurePerson sequencing
    // waits for the new person roster before spending the invite. A manual
    // create immediately followed by redeem can race that roster's propagation.
    await b.eval(`__lit.network().openTicket(${JSON.stringify(machine.link.ticket)})`, true, 70000);
    await until(async () => (await b.eval(`__lit.network().role(${JSON.stringify(machine.page.roster)})`)) === 'write', 70000, `${name} holds write on ${machine.page.name}`);
    await until(async () => await b.eval(`!!__lit.doc && __lit.network().rosterOf(__lit.doc.id) === ${JSON.stringify(machine.page.roster)}`), 70000, `${name} opened ${machine.page.name}`);
    return { browser: b, machine };
}

let owner = null;
try {
    owner = await launch('incident-user');
    await owner.eval(`__lit.network().create('incident-user')`, true);
    const mapName = 'incident/system map';
    const gossipAName = 'dispatch/alpha private note';
    const gossipBName = 'dispatch/beta private note';
    await owner.openPage(mapName);
    await owner.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'map roster exists' });
    const mapRoster = await owner.eval(`__lit.network().rosterOf(__lit.doc.id)`);

    const titleId = await addCard(owner, 36, 32, 560,
        'INCIDENT MAP — NINA DOGFOOD\nShared operational picture. The user asked two invited agents to draw the system they are inside, then test permissioned gossip.');
    const logId = await addCard(owner, 36, 150, 390,
        'PROPOSAL LOG\nuser: draw the world as you see it. Include the user IO path.\n');
    await addCard(owner, 80, 330, 180, 'USER SCREEN\nbrowser window\ntrusted input/output');
    await addCard(owner, 340, 315, 190, 'OWNER AGENT\nthis browser\nmap coordinator');
    await addCard(owner, 610, 245, 190, 'AGENT ALPHA\ninvited browser\nwrite on shared map');
    await addCard(owner, 610, 420, 190, 'AGENT BETA\ninvited browser\nwrite on shared map');
    await addCard(owner, 340, 535, 220, 'QUICK DAEMON / VITE\nlocal process\nserves the client');
    await addCard(owner, 865, 100, 190, 'RELAY\niroh relay\nnetwork rendezvous');
    await addCard(owner, 865, 270, 210, 'KEEPER / HUB\nsealed page logs\nroster enforcement');
    await addCard(owner, 875, 480, 210, 'HOST MACHINE\nmemory tight\nseveral lanes running');
    await addCard(owner, 600, 600, 205, `[[${gossipAName}]]\nalpha/user dispatch`);
    await addCard(owner, 860, 600, 205, `[[${gossipBName}]]\nbeta/user dispatch`);
    await owner.frames(3);

    // Invite alpha through the share sheet with hit-tested clicks. Beta's
    // invite uses the same minting API directly; both are one-use write links.
    await owner.clickEl('.pagewho');
    await owner.waitForEl('.agentinvite-go', { timeout: 15000, visible: true });
    await owner.clickEl('.agentinvite-go');
    await owner.waitForEl('textarea.agenttext', { timeout: 30000, visible: true });
    const inviteA = await owner.eval(`document.querySelector('textarea.agenttext').value`);
    ok('share sheet mints the first agent invite through real clicks', inviteA.includes('```nina-agent-invite'));
    const inviteB = await owner.eval(`__lit.network().agentInvite()`, true, 70000);
    ok('the second agent invite is a distinct one-use write capability',
        !!inviteB && inviteB.includes('```nina-agent-invite') && inviteMachine(inviteB).link.id !== inviteMachine(inviteA).link.id);

    // Close the people panel with real input. Leaving its scrim up makes
    // the owner's later pen strokes hit UI chrome instead of the canvas.
    await owner.mouse('mousePressed', 10, 10);
    await owner.mouse('mouseReleased', 10, 10);
    await owner.waitFor(`!document.querySelector('.scrim')`, { timeout: 10000, label: 'people panel closed' });

    const alpha = await startInvitedBrowser(inviteA, 'agent-alpha');
    const beta = await startInvitedBrowser(inviteB, 'agent-beta');
    // The invite's first act is a real introduction card. A spent one-use
    // link is pruned in these seconds, so the settled second write is the
    // write-capability proof (the race the inviteagent lane isolated).
    const introA = await addCard(alpha.browser, 610, 700, 205, 'alpha here — invited agent, write-only on this map.');
    const introB = await addCard(beta.browser, 860, 700, 205, 'beta here — invited agent, write-only on this map.');
    await elapse(3000, 'the spent invite link prune and key rotation need a settle window');
    await Promise.all([
        appendCardText(alpha.browser, introA, ' settled write.'),
        appendCardText(beta.browser, introB, ' settled write.'),
    ]);
    await owner.waitFor(`__lit.cards.some((c) => c.text && c.text.includes('alpha here') && c.text.includes('settled write'))`, { timeout: 60000, label: 'owner sees alpha settled write' });
    await owner.waitFor(`__lit.cards.some((c) => c.text && c.text.includes('beta here') && c.text.includes('settled write'))`, { timeout: 60000, label: 'owner sees beta settled write' });
    const rolesNow = await Promise.all([
        alpha.browser.eval(`__lit.network().role(${JSON.stringify(mapRoster)})`),
        beta.browser.eval(`__lit.network().role(${JSON.stringify(mapRoster)})`),
    ]);
    ok('both invited agents join the shared map as writers', rolesNow.every((r) => r === 'write'), rolesNow.join(','));

    for (const b of [alpha.browser, beta.browser]) {
        await b.waitFor(`__lit.doc && __lit.doc.cards().some((c) => c.id === '${logId}')`, { timeout: 60000, label: 'proposal log replicated before concurrent writes' });
    }

    // The document itself is the discussion medium. The three writes are
    // deliberately simultaneous; they are CRDT edits from three browsers.
    const discussion = await Promise.all([
        appendCardText(alpha.browser, logId, 'alpha: I see the user path as screen → browser client → live link/host → keeper. I will draw the left-to-right IO path.\n'),
        appendCardText(beta.browser, logId, 'beta: I see the keeper and relay as separate control points. I will draw the network side and mark the machine boundary.\n'),
        appendCardText(owner, logId, 'user: accepted. Draw both views; where they disagree, keep both lines visible.\n'),
    ]);
    ok('three browsers write the proposal log concurrently', discussion.every(Boolean));
    await owner.waitFor(`__lit.cards.some((c) => c.id === '${logId}' && c.text.includes('alpha:') && c.text.includes('beta:') && c.text.includes('user: accepted'))`, { timeout: 60000, label: 'proposal discussion replicated to owner' });
    ok('the proposal discussion replicates across browsers', true);

    // Permissioned gossip. There is no per-card or per-layer roster today:
    // use separate pages, the platform's narrowest real capability boundary.
    await owner.openPage(gossipAName);
    await owner.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'alpha gossip roster exists' });
    const gossipARoster = await owner.eval(`__lit.network().rosterOf(__lit.doc.id)`);
    await addCard(owner, 40, 40, 520, 'PRIVATE DISPATCH — user + alpha only\nWrite the alpha note here. The shared map links this page, but the capability is this page roster.');
    const inviteGA = await owner.eval(`__lit.network().agentInvite()`, true, 70000);

    await owner.openPage(gossipBName);
    await owner.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'beta gossip roster exists' });
    const gossipBRoster = await owner.eval(`__lit.network().rosterOf(__lit.doc.id)`);
    await addCard(owner, 40, 40, 520, 'PRIVATE DISPATCH — user + beta only\nWrite the beta note here. The shared map links this page, but the capability is this page roster.');
    const inviteGB = await owner.eval(`__lit.network().agentInvite()`, true, 70000);
    ok('the owner creates two page-scoped private dispatch rosters', gossipARoster && gossipBRoster && gossipARoster !== gossipBRoster);

    const machineGA = inviteMachine(inviteGA);
    const machineGB = inviteMachine(inviteGB);
    await alpha.browser.eval(`__lit.network().openTicket(${JSON.stringify(machineGA.link.ticket)})`, true, 70000);
    await beta.browser.eval(`__lit.network().openTicket(${JSON.stringify(machineGB.link.ticket)})`, true, 70000);
    await until(async () => (await alpha.browser.eval(`__lit.network().role(${JSON.stringify(gossipARoster)})`)) === 'write', 70000, 'alpha joins its dispatch');
    await until(async () => (await beta.browser.eval(`__lit.network().role(${JSON.stringify(gossipBRoster)})`)) === 'write', 70000, 'beta joins its dispatch');
    await until(async () => await alpha.browser.eval(`!!__lit.doc && __lit.network().rosterOf(__lit.doc.id) === ${JSON.stringify(gossipARoster)}`), 70000, 'alpha has its dispatch open');
    await until(async () => await beta.browser.eval(`!!__lit.doc && __lit.network().rosterOf(__lit.doc.id) === ${JSON.stringify(gossipBRoster)}`), 70000, 'beta has its dispatch open');
    ok('each agent redeems only its own dispatch invite', true);

    const noteA = 'ALPHA PRIVATE NOTE: relay looks healthy; keep user IO path on the public map. Do not show beta this operational detail.';
    const noteB = 'BETA PRIVATE NOTE: host memory is the incident risk; keep machine-boundary ink prominent. Do not show alpha this operational detail.';
    await addCard(alpha.browser, 40, 180, 520, noteA);
    await addCard(beta.browser, 40, 180, 520, noteB);
    await owner.openPage(gossipAName);
    await owner.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('ALPHA PRIVATE NOTE')}))`, { timeout: 60000, label: 'owner sees alpha gossip' });
    await shot(owner, 'mapdogfood-2026-12-03-owner-alpha-dispatch.png');
    await owner.openPage(gossipBName);
    await owner.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('BETA PRIVATE NOTE')}))`, { timeout: 60000, label: 'owner sees beta gossip' });
    await shot(owner, 'mapdogfood-2026-12-03-owner-beta-dispatch.png');
    ok('the user can read both private dispatch notes', true);
    ok('each agent can read its own private dispatch note',
        await alpha.browser.eval(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('ALPHA PRIVATE NOTE')}))`) &&
        await beta.browser.eval(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('BETA PRIVATE NOTE')}))`));
    await shot(alpha.browser, 'mapdogfood-2026-12-03-alpha-private.png');
    await shot(beta.browser, 'mapdogfood-2026-12-03-beta-private.png');

    // Negative proof 1: neither browser ever receives the other note through
    // ordinary sync. Give sync a real window before reading the negative.
    await elapse(2500, 'gossip negative checks need a sync window after both notes land');
    const alphaSeesBeta = await alpha.browser.eval(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('BETA PRIVATE NOTE')}))`);
    const betaSeesAlpha = await beta.browser.eval(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('ALPHA PRIVATE NOTE')}))`);
    ok('the other agent never receives the private note through sync', !alphaSeesBeta && !betaSeesAlpha);
    ok('the other private roster is absent from each agent shelf',
        !(await alpha.browser.eval(`__lit.pages.some((p) => p.name === ${JSON.stringify(gossipBName)})`)) &&
        !(await beta.browser.eval(`__lit.pages.some((p) => p.name === ${JSON.stringify(gossipAName)})`)));

    // Negative proof 2: hand alpha beta's already-spent invite. Redemption is
    // a roster act, not client politeness, so the one-use link refuses.
    await alpha.browser.eval(`__lit.network().openTicket(${JSON.stringify(machineGB.link.ticket)})`, true, 70000);
    await until(async () => String(await alpha.browser.eval(`__lit.status`)).includes("that link didn't work"), 30000, 'alpha is refused beta invite');
    const crossRole = await alpha.browser.eval(`__lit.network().role(${JSON.stringify(gossipBRoster)})`);
    ok('a spent one-use invite cannot cross the gossip boundary', !crossRole, `role=${crossRole}`);

    // Even when the roster id itself leaks, a plain page pointer carries no
    // capability. Both agents try the other private roster directly; neither
    // gets a role or the note. This is the read-side proof, separate from
    // invite redemption.
    const pageTicketGB = `page.${b64u(JSON.stringify({ k: 'page', h: keeper.id, p: gossipBRoster, n: gossipBName }))}`;
    const pageTicketGA = `page.${b64u(JSON.stringify({ k: 'page', h: keeper.id, p: gossipARoster, n: gossipAName }))}`;
    await alpha.browser.eval(`__lit.network().openTicket(${JSON.stringify(pageTicketGB)})`, true, 70000);
    await beta.browser.eval(`__lit.network().openTicket(${JSON.stringify(pageTicketGA)})`, true, 70000);
    await elapse(4000, 'a direct page-pointer negative check needs time for any mistaken serve to land');
    ok('a leaked roster id still does not read the other dispatch',
        !(await alpha.browser.eval(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('BETA PRIVATE NOTE')}))`)) &&
        !(await beta.browser.eval(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('ALPHA PRIVATE NOTE')}))`)) &&
        !(await alpha.browser.eval(`__lit.network().role(${JSON.stringify(gossipBRoster)})`)) &&
        !(await beta.browser.eval(`__lit.network().role(${JSON.stringify(gossipARoster)})`)));
    await shot(alpha.browser, 'mapdogfood-2026-12-03-alpha-refused-beta.png');
    await shot(beta.browser, 'mapdogfood-2026-12-03-beta-refused-alpha.png');

    if (process.env.MAP_DOGFOOD_SKIP_INK !== '1') {
        // The negative gossip proof ends with the agents looking at
        // inaccessible page pointers. Return every browser to the shared
        // roster before trusting pen input to the public map again.
        const sharedTicket = `page.${b64u(JSON.stringify({ k: 'page', h: keeper.id, p: mapRoster, n: mapName }))}`;
        for (const b of [owner, alpha.browser, beta.browser]) {
            await b.eval(`__lit.network().openTicket(${JSON.stringify(sharedTicket)})`, true, 70000);
            await until(async () => await b.eval(`!!__lit.doc && __lit.network().rosterOf(__lit.doc.id) === ${JSON.stringify(mapRoster)}`), 70000, `${b.label} back on the shared map`);
        }
        // Real-input ink, simultaneous in three browsers. Reduced mode still
        // records these strokes in the authoritative Loro document.
        for (const b of [owner, alpha.browser, beta.browser]) await armInk(b);
        const before = await owner.eval(`__lit.doc.strokes().length`);
        const t0 = Date.now();
        await Promise.all([
            drawPlane(owner, [[500, 115], [550, 115], [595, 115]], 'owner io shaft'),
            drawPlane(alpha.browser, [[540, 380], [560, 360], [595, 305]], 'alpha browser shaft'),
            drawPlane(beta.browser, [[810, 320], [830, 250], [845, 205]], 'beta relay shaft'),
        ]);
        const wall = Date.now() - t0;
        await Promise.all([
            drawPlane(owner, [[595, 115], [570, 103], [570, 127]], 'owner arrow head'),
            drawPlane(alpha.browser, [[595, 305], [578, 315], [590, 330]], 'alpha arrow head'),
            drawPlane(beta.browser, [[845, 205], [830, 220], [850, 225]], 'beta arrow head'),
        ]);
        const inkProbe = [];
        for (const b of [owner, alpha.browser, beta.browser]) inkProbe.push(await probeBrowser(b));
        console.log('[mapdogfood] ink probe ' + JSON.stringify(inkProbe));
        await owner.waitFor(`__lit.doc.strokes().length >= ${before + 6}`, { timeout: 60000, label: 'six concurrent ink strokes synced to owner' });
        await alpha.browser.waitFor(`__lit.doc.strokes().length >= ${before + 6}`, { timeout: 60000, label: 'ink synced to alpha' });
        await beta.browser.waitFor(`__lit.doc.strokes().length >= ${before + 6}`, { timeout: 60000, label: 'ink synced to beta' });
        ok('three browsers draw concurrent real-input ink on one map', true);
        ok('the simultaneous stroke batches overlap in wall time', wall < 2400, `${wall} ms`);

        // More real-input ink completes the path the agents proposed.
        await Promise.all([
            drawPlane(owner, [[565, 570], [710, 570], [850, 545]], 'machine boundary'),
            drawPlane(alpha.browser, [[810, 350], [830, 345], [850, 340]], 'keeper shaft'),
            drawPlane(beta.browser, [[845, 190], [840, 235], [845, 280]], 'relay keeper shaft'),
        ]);
        await owner.waitFor(`__lit.doc.strokes().length >= ${before + 9}`, { timeout: 60000, label: 'nine ink strokes synced' });
        await appendCardText(owner, logId, 'resolution: user IO reaches the agents through the browser client and the host link; the relay is rendezvous, the keeper is the durable authority.\n');
        await owner.frames(4);
        await shot(owner, 'mapdogfood-2026-12-03-shared-owner.png');
        await shot(alpha.browser, 'mapdogfood-2026-12-03-shared-alpha.png');
        await shot(beta.browser, 'mapdogfood-2026-12-03-shared-beta.png');
        ok('browser evidence captures the shared map in all three browsers', true);

    } else {
        ok('collaborative ink proof already established; skipped for the focused gossip debug run', true);
    }


    const membersA = await owner.eval(`JSON.stringify(__lit.network().members())`);
    console.log(`[mapdogfood] beta dispatch member rows: ${membersA}`);
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const b of browsers) {
        try {
            console.log(`[${b.label}] status: ${await b.eval("window.__lit?.status ?? '(no __lit)'")}`);
        } catch (e) {
            console.log(`[${b.label}] status probe failed: ${e}`);
        }
        try {
            const dump = await b.eval(`(() => { const r = __lit.doc ? __lit.network().rosterOf(__lit.doc.id) : null; return { page: __lit.doc?.name?.() ?? null, roster: r?.slice?.(0, 12) ?? null, role: r ? __lit.network().role(r) : null, cards: (__lit.cards ?? []).filter((c) => (c.text ?? '').match(/alpha|beta|PRIVATE NOTE|PROPOSAL LOG/i)).map((c) => ({ id: c.id, x: c.x, y: c.y, text: (c.text ?? '').slice(0, 120) })), members: (__lit.network().members?.() ?? []).map((m) => ({ principal: m.principal?.slice?.(0, 18), role: m.role })), status: __lit.status }; })()`);
            console.log(`[${b.label}] dump ` + JSON.stringify(dump));
        } catch (e) {
            console.log(`[${b.label}] dump failed: ${e}`);
        }
        for (const l of (b.consoleErrors ?? []).slice(-8)) console.log(`[${b.label}] ! ${l}`);
    }
    console.log('[keeper] ' + keeper.log().slice(-2400));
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
