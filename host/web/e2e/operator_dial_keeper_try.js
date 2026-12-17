// Live two-browser E2E for dial numbers on the Memex keeper (spec `dial.*`):
// a real relay, a real `literate-keeper` debug build, two Chrome profiles
// that are two Memex persons. No dial HTTP server: claims, presence, rings,
// WebRTC signals and voicemail all go through the keeper.
//
//     node e2e/operator_dial_keeper_try.js
//     LIT_E2E_SHOTS=/path/to/shots node e2e/operator_dial_keeper_try.js
//
// r[verify dial.ext.reserved] r[verify dial.ext.claim] r[verify dial.ext.lookup]
// r[verify dial.ring.signal] r[verify dial.voicemail.dropbox]
//
// Needs the keeper debug build (cargo build -p literate-keeper) and the wasm
// packages, as network_try.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const SHOTS_DIR = process.env.LIT_E2E_SHOTS || '';
if (SHOTS_DIR) mkdirSync(SHOTS_DIR, { recursive: true });

const results = [];
const ok = (name, cond, detail = '') => {
    const line = `${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`;
    results.push(line);
    console.log(line);
};

const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    '--mute-audio',
];

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
console.log(`[dial] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;

const net = (expr) => `__lit.network()${expr}`;
const store = (expr) => `(async () => { const m = await __lit.mod('operator0'); return m.operator0${expr}; })()`;

async function saveShot(driver, filename) {
    if (!SHOTS_DIR) return;
    const { data } = await driver.send('Page.captureScreenshot', { format: 'png' });
    const fullPath = join(SHOTS_DIR, filename);
    writeFileSync(fullPath, Buffer.from(data, 'base64'));
    console.log(`[shot] ${fullPath}`);
}

async function setViewport(driver, width, height, mobile = false) {
    await driver.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: mobile ? 2 : 1, mobile });
}

async function typeInto(driver, selector, value) {
    await driver.clickEl(selector);
    const left = await driver.eval(`document.querySelector(${JSON.stringify(selector)})?.value?.length ?? 0`);
    await driver.key('End');
    for (let i = 0; i < left; i++) await driver.key('Backspace');
    if (value) await driver.typeKeys(value);
}

/// Open the dialer on `ext` with a full navigation (the identity stays in
/// the profile), then wait for the keeper link and the store's lookup.
async function openDial(driver, ext) {
    await driver.navigate(`${url}#/dial/${ext}`);
    await driver.waitForEl('[data-testid="operator0-dialer"]', { timeout: 60000, visible: true });
    await driver.waitFor(net('.connected'), { timeout: 120000, label: `${driver.label} linked` });
    await driver.waitFor(store('.backendOnline'), { timeout: 30000, label: `${driver.label} dialer on the keeper` });
}

/// Open the owner drawer (closed after a navigation) and its inbox tab.
async function openInbox(driver) {
    await driver.waitForEl('[data-testid="operator0-owner-toggle"]', { timeout: 20000, visible: true });
    if (!(await driver.eval(`!!document.querySelector('[data-testid="operator0-owner-drawer"]')`))) {
        await driver.clickEl('[data-testid="operator0-owner-toggle"]');
    }
    await driver.waitForEl('[data-testid="operator0-inbox-tab"]', { timeout: 10000, visible: true });
    await driver.clickEl('[data-testid="operator0-inbox-tab"]');
}

const A = await Driver.launch({ args: MEDIA_ARGS, pooled: false });
const B = await Driver.launch({ args: MEDIA_ARGS, pooled: false });
A.label = 'A';
B.label = 'B';

try {
    await setViewport(A, 1440, 900);
    await setViewport(B, 1440, 900);
    for (const b of [A, B]) await b.boot(url);
    for (const b of [A, B]) await b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked` });
    const timed = async (what, b, expr) => {
        const t0 = Date.now();
        const v = await b.eval(net(expr), true);
        console.log(`[dial] ${b.label} ${what} took ${Date.now() - t0} ms`);
        return v;
    };
    await timed('create', A, `.create('alice')`);
    await timed('create', B, `.create('bob')`);
    ok('A claims @alice', (await timed('claim', A, `.claim('alice')`)) === null);
    ok('B claims @bob', (await timed('claim', B, `.claim('bob')`)) === null);
    const alice = await A.eval(net('.person'));
    const bob = await B.eval(net('.person'));
    ok('two distinct Memex persons', !!alice && !!bob && alice !== bob, JSON.stringify({ alice, bob }));

    // -----------------------------------------------------------------
    // 1. #/dial/0 renders the Operator (ext. 0) and never offers a claim
    // -----------------------------------------------------------------
    await openDial(A, '0');
    await A.waitFor(`document.querySelector('[data-testid="operator0-dialer"]')?.textContent?.includes('the Operator')`, { timeout: 15000, label: 'ext 0 renders the Operator' });
    await A.eval(store(`.lookupExtension('0')`), true);
    await elapse(500, 'let a wrong unclaimed state paint if it were going to');
    const op0 = await A.eval(`(() => {
        const root = document.querySelector('[data-testid="operator0-dialer"]');
        const mark = document.querySelector('.op0-mark');
        const text = root?.textContent || '';
        return {
            operator: text.includes('the Operator'),
            ext0: text.includes('ext. 0'),
            whos: text.includes("Who's calling?"),
            claim0: text.includes('Claim #0'),
            available: text.includes('available to claim'),
            bg: getComputedStyle(root).backgroundColor,
            purple: mark ? getComputedStyle(mark).backgroundColor : '',
        };
    })()`);
    ok('#/dial/0 shows "the Operator" (ext. 0)', op0.operator && op0.ext0, JSON.stringify(op0));
    ok('#/dial/0 shows "Who\'s calling?"', op0.whos, JSON.stringify(op0));
    ok('#/dial/0 never shows "Claim #0" or "available to claim"', !op0.claim0 && !op0.available, JSON.stringify(op0));
    ok('#/dial/0 is crisp white + Redbud purple #9f0f80', op0.bg === 'rgb(255, 255, 255)' && op0.purple === 'rgb(159, 15, 128)', JSON.stringify(op0));
    ok('ext 0 is never marked unclaimed', (await A.eval(store(`.isUnclaimed('0')`), true)) === false);
    await saveShot(A, '01-operator0.png');

    // A person's raw claim of a reserved number is refused by the keeper itself.
    const reserved = await A.eval(`(async () => {
        try { await (await __lit.mod('soc')).soc.channels.put('dial.ext.911', ['dial:dir', 'dial:ext:911'], '{}'); return 'admitted'; }
        catch (e) { return String(e?.message || e); }
    })()`, true);
    ok('the keeper refuses a person\'s claim of #911 as reserved', /reserved/.test(reserved), reserved);

    // -----------------------------------------------------------------
    // 2. A claims #42; B's claim of #42 is refused by the keeper
    // -----------------------------------------------------------------
    await A.clickEl('[data-testid="operator0-open-claim"]');
    await A.waitForEl('[data-testid="operator0-claim-panel"]', { timeout: 10000, visible: true });
    await typeInto(A, '[data-testid="operator0-claim-digits"]', '42');
    await A.waitFor(`document.querySelector('[data-testid="operator0-claim-availability"]')?.textContent?.includes('#42 is available')`, { timeout: 15000, label: 'A sees #42 available' });
    await typeInto(A, '[data-testid="operator0-claim-name"]', 'Alice');
    await A.clickEl('[data-testid="operator0-claim-submit"]');
    await A.waitFor(`document.querySelector('[data-testid="operator0-dialer"]')?.getAttribute('data-ext') === '42' && !!document.querySelector('[data-testid="operator0-owner-drawer"]')`, { timeout: 20000, label: 'A claimed #42' });
    ok('User A claimed #42', true);
    await saveShot(A, '02-claimed-42.png');

    await openDial(B, '0');
    await B.clickEl('[data-testid="operator0-open-claim"]');
    await B.waitForEl('[data-testid="operator0-claim-panel"]', { timeout: 10000, visible: true });
    await typeInto(B, '[data-testid="operator0-claim-digits"]', '42');
    await B.waitFor(`document.querySelector('[data-testid="operator0-claim-availability"]')?.textContent?.includes('Taken')`, { timeout: 15000, label: 'B sees #42 taken' });
    await B.clickEl('[data-testid="operator0-claim-submit"]');
    await B.waitFor(`document.querySelector('[data-testid="operator0-claim-error"]')?.textContent?.includes('already claimed')`, { timeout: 15000, label: 'B is refused #42' });
    const sugs = await B.eval(`document.querySelectorAll('[data-testid^="operator0-sug-"]').length`);
    ok('User B\'s claim of #42 is refused by the keeper, with suggestions', sugs > 0, `suggestions=${sugs}`);
    // The refusal is the keeper's: a raw put from B is refused as taken.
    const raw = await B.eval(`(async () => {
        try { await (await __lit.mod('soc')).soc.channels.put('dial.ext.42', ['dial:dir', 'dial:ext:42'], '{"ext":"42"}'); return 'admitted'; }
        catch (e) { return String(e?.message || e); }
    })()`, true);
    ok('a raw second claim of #42 is refused as taken', /taken/.test(raw), raw);
    await saveShot(B, '03-claim-refused.png');

    // -----------------------------------------------------------------
    // 3a. B dials #42 while A is online: live presence, ring, WebRTC
    // -----------------------------------------------------------------
    await A.clickEl('[data-mode-opt="offline"]');
    await A.waitFor(`document.querySelector('[data-testid="operator0-dialer"]')?.getAttribute('data-mode') === 'offline'`, { timeout: 10000 });
    await openDial(B, '42');
    await B.waitFor(`document.querySelector('[data-testid="operator0-presence-pill"]')?.textContent?.includes('Offline')`, { timeout: 15000, label: 'B sees #42 Offline' });
    await A.clickEl('[data-mode-opt="live_direct"]');
    await B.waitFor(`document.querySelector('[data-testid="operator0-presence-pill"]')?.textContent?.includes('Live · Direct')`, { timeout: 15000, label: 'B sees #42 go Live without reload' });
    ok('presence change reaches B live through the keeper', true);

    await typeInto(B, '[data-testid="operator0-caller-input"]', 'Bob');
    await B.clickEl('[data-testid="operator0-primary-cta"]');
    await A.waitForEl('[data-testid="operator0-incoming-ring"]', { timeout: 15000, visible: true });
    const ringText = await A.eval(`document.querySelector('[data-testid="operator0-incoming-ring"]')?.textContent || ''`);
    ok('User A hears B\'s live ring on #42', ringText.includes('Bob') && ringText.includes('#42'), ringText);
    await A.clickEl('[data-testid="operator0-ring-accept"]');
    try {
        await A.waitFor(`document.querySelector('[data-testid="operator0-dialer"]')?.getAttribute('data-webrtc-state') === 'connected'`, { timeout: 20000, label: 'A WebRTC connected' });
        await B.waitFor(`document.querySelector('[data-testid="operator0-dialer"]')?.getAttribute('data-webrtc-state') === 'connected'`, { timeout: 20000, label: 'B WebRTC connected' });
        ok('1:1 WebRTC call connects over keeper signalling (both sides)', true);
    } catch (e) {
            const diag = async (b) => b.eval(`(async () => { const o = (await __lit.mod('operator0')).operator0; return { phase: o.liveCallPhase, rtc: o.webrtcState, sent: o.webrtcSignalsSent, status: o.liveCallStatus }; })()`, true);
        ok('1:1 WebRTC call connects over keeper signalling (both sides)', false, JSON.stringify({ A: await diag(A), B: await diag(B), e: String(e) }));
    }
    await saveShot(A, '04-live-call.png');
    await B.clickEl('[data-testid="operator0-hangup"]');
    await A.waitFor(`!document.querySelector('[data-testid="operator0-active-call"]')`, { timeout: 15000, label: 'A call ended' });
    ok('hang-up reaches the other side', true);

    // Group call: A opens the room, B joins, both count 2.
    // Answering a direct call closes the owner's controls.
    await A.clickEl('[data-testid="operator0-owner-toggle"]');
    await A.clickEl('[data-mode-opt="live_group"]');
    await B.waitFor(`document.querySelector('[data-testid="operator0-presence-pill"]')?.textContent?.includes('Group Call')`, { timeout: 15000, label: 'B sees #42 Group Call' });
    await A.clickEl('[data-testid="operator0-owner-join-group"]');
    await A.waitFor(`document.querySelector('[data-testid="operator0-live-group-count"]')?.textContent?.includes('1 online')`, { timeout: 15000, label: 'A alone in the room' });
    await B.clickEl('[data-testid="operator0-primary-cta"]');
    await A.waitFor(`document.querySelector('[data-testid="operator0-live-group-count"]')?.textContent?.includes('2 online')`, { timeout: 15000, label: 'A sees 2 online' });
    await B.waitFor(`document.querySelector('[data-testid="operator0-live-group-count"]')?.textContent?.includes('2 online')`, { timeout: 15000, label: 'B sees 2 online' });
    ok('group call roster reaches 2 online in both browsers', true);
    await saveShot(B, '05-group-call.png');
    await B.clickEl('[data-testid="operator0-hangup"]');
    await A.waitFor(`document.querySelector('[data-testid="operator0-live-group-count"]')?.textContent?.includes('1 online')`, { timeout: 15000, label: 'A sees B leave' });
    ok('leaving the group reaches the other member', true);
    await A.clickEl('[data-testid="operator0-hangup"]');

    // -----------------------------------------------------------------
    // 3b. A goes away: B's ring finds nobody and B leaves a voicemail
    // -----------------------------------------------------------------
    await A.clickEl('[data-mode-opt="live_direct"]');
    await B.waitFor(`document.querySelector('[data-testid="operator0-presence-pill"]')?.textContent?.includes('Live · Direct')`, { timeout: 15000, label: 'B sees Live again' });
    await A.navigate('about:blank');
    await elapse(1500, 'let A\'s link drop at the keeper');
    await openDial(B, '42');
    await B.clickEl('[data-testid="operator0-primary-cta"]');
    await B.waitForEl('[data-testid="operator0-voicemail-panel"]', { timeout: 20000, visible: true });
    ok('with A offline, B\'s ring falls through to voicemail', true);
    await B.clickEl('[data-testid="operator0-rec-start"]');
    await B.waitForEl('[data-testid="operator0-rec-stop"]', { timeout: 10000, visible: true });
    await elapse(1200, 'record 1.2s of fake-mic WebM/Opus voicemail audio');
    await B.clickEl('[data-testid="operator0-rec-stop"]');
    await B.waitFor(`document.querySelector('[data-testid="operator0-rec-timer"]')?.textContent?.includes('Recorded')`, { timeout: 10000, label: 'B recording encoded' });
    await typeInto(B, '[data-testid="operator0-vm-text"]', 'Hey Alice, keeper voicemail test.');
    await B.clickEl('[data-testid="operator0-vm-send"]');
    await B.waitForEl('[data-testid="operator0-voicemail-sent"]', { timeout: 20000, visible: true });
    ok('User B left an audio + text voicemail', true);

    // B cannot read A's inbox: the keeper serves B only B's own notes, and
    // B's store holds no voicemail for #42.
    const bInbox = await B.eval(store(`.inboxOf('42').length`), true);
    ok('B\'s dialer holds no voicemail for #42', bInbox === 0, `count=${bInbox}`);
    const bAck = await B.eval(`(async () => (await __lit.network().hub.ack([1, 2, 3, 4, 5])).length)()`, true);
    ok('B cannot delete notes in A\'s inbox (ack frees nothing)', bAck === 0, `freed=${bAck}`);

    // A comes back: the voicemail is waiting, plays, and survives a reload.
    await openDial(A, '42');
    await openInbox(A);
    await A.waitFor(`document.querySelector('[data-testid="operator0-inbox-list"]')?.textContent?.includes('keeper voicemail test')`, { timeout: 30000, label: 'A sees B\'s voicemail' });
    ok('User A opens the inbox and sees B\'s voicemail', true);
    const audio = async () =>
        A.eval(`(async () => {
            for (let i = 0; i < 100 && !document.querySelector('[data-testid="operator0-inbox-audio"]'); i++) await new Promise((r) => setTimeout(r, 100));
            const el = document.querySelector('[data-testid="operator0-inbox-audio"]');
            if (!el) return { found: false };
            const res = await fetch(el.getAttribute('src'));
            const buf = await res.arrayBuffer();
            return { found: true, type: res.headers.get('content-type') || (await res.blob?.())?.type, bytes: buf.byteLength };
        })()`, true);
    const a1 = await audio();
    ok('the voicemail recording opens from its sealed blob', a1.found && a1.bytes > 100, JSON.stringify(a1));
    await saveShot(A, '06-voicemail-inbox.png');
    await A.navigate('about:blank');
    await openDial(A, '42');
    await openInbox(A);
    await A.waitFor(`document.querySelector('[data-testid="operator0-inbox-list"]')?.textContent?.includes('keeper voicemail test')`, { timeout: 30000, label: 'A still sees the voicemail after reload' });
    const a2 = await audio();
    ok('the voicemail persists across reload, recording included', a2.found && a2.bytes > 100, JSON.stringify(a2));

    // Deleting it frees the note at the keeper.
    const before = await A.eval(store(`.inboxOf('42')[0]?.post_id ?? null`), true);
    await A.eval(store(`.deleteRemoteVoicemail('42', (await __lit.mod('operator0')).operator0.inboxOf('42')[0].id)`), true);
    const again = await A.eval(`(async () => (await __lit.network().hub.ack([${JSON.stringify(before)}])).length)()`, true);
    ok('A deleted the voicemail at the keeper (a second ack frees nothing)', before !== null && again === 0, JSON.stringify({ before, again }));

    ok('zero uncaught page exceptions', A.uncaughtExceptions.length === 0 && B.uncaughtExceptions.length === 0, JSON.stringify({ A: A.uncaughtExceptions, B: B.uncaughtExceptions }));
} catch (e) {
    ok('script ran to the end', false, String(e?.stack || e));
    try { console.log('[keeper] ' + keeper.log().slice(-3000)); } catch {}
    for (const b of [A, B]) {
        try { console.log(`[${b.label}] ` + JSON.stringify(await b.eval(`(async () => { const o = (await __lit.mod('operator0')).operator0; return { ext: o.activeExt, online: o.backendOnline, err: o.backendError, phase: o.liveCallPhase, status: o.liveCallStatus, conn: __lit.network().connected }; })()`, true))); } catch {}
        await saveShot(b, `fail-${b.label}.png`).catch(() => {});
    }
} finally {
    if (process.env.LIT_DIAL_KEEPER_LOG) {
        try { console.log('[keeper] ' + keeper.log().slice(0, 4000)); } catch {}
    }
    await A.close().catch(() => {});
    await B.close().catch(() => {});
    await closeVite?.();
    keeper.stop();
    relay.stop();
}

const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n=== SUMMARY: ${results.length - failed.length}/${results.length} passed ===`);
process.exit(failed.length > 0 ? 1 : 0);
