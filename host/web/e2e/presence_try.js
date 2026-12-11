// Peer cursor presence: two tabs in ONE browser share a
// BroadcastChannel. B should see A's labelled ghost cursor, live.
// The Driver attaches to one page target, so the second tab is opened
// and driven over the browser-level websocket (Target.createTarget +
// flatten attach; session commands carry a sessionId).
//   node e2e/presence_try.js
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const { base: BASE, close: closeVite } = await serve();

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const driver = await Driver.launch();

/** Open another tab in the driver's browser; returns {eval, waitFor,
 *  mouse, navigate, ws}. Same browser + same origin = the two tabs'
 *  BroadcastChannels see each other. */
async function openTab() {
    const portFile = join(driver.profile, 'DevToolsActivePort');
    const port = parseInt(readFileSync(portFile, 'utf8').split('\n')[0]);
    const { webSocketDebuggerUrl } = await (
        await fetch(`http://127.0.0.1:${port}/json/version`)
    ).json();
    const ws = new WebSocket(webSocketDebuggerUrl);
    await new Promise((res, rej) => {
        ws.onopen = res;
        ws.onerror = rej;
    });
    let id = 0;
    const pending = new Map();
    ws.onmessage = (ev) => {
        const m = JSON.parse(ev.data);
        if (m.id && pending.has(m.id)) {
            const p = pending.get(m.id);
            pending.delete(m.id);
            m.error ? p.rej(new Error(m.error.message)) : p.res(m.result);
        }
    };
    const bsend = (method, params = {}, sessionId) =>
        new Promise((res, rej) => {
            const i = ++id;
            pending.set(i, { res, rej });
            ws.send(JSON.stringify({ id: i, method, params, ...(sessionId ? { sessionId } : {}) }));
        });
    const { targetId } = await bsend('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await bsend('Target.attachToTarget', { targetId, flatten: true });
    const send = (method, params = {}) => bsend(method, params, sessionId);
    const eval2 = async (expr, awaitPromise = false) => {
        const r = await send('Runtime.evaluate', {
            expression: expr,
            awaitPromise,
            returnByValue: true,
        });
        if (r.exceptionDetails)
            throw new Error(
                `tabB eval failed: ${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}\n  expr: ${expr.slice(0, 140)}`,
            );
        return r.result?.value;
    };
    const waitFor = async (expr, { timeout = 30000, label = expr } = {}) => {
        const t0 = Date.now();
        for (;;) {
            const v = await eval2(expr).catch(() => undefined);
            if (v) return v;
            if (Date.now() - t0 > timeout) throw new Error(`tabB waitFor timed out: ${label}`);
            await elapse(50, 'poll interval: tab B is a raw CDP session, not a Driver');
        }
    };
    const mouse = (type, x, y) =>
        send('Input.dispatchMouseEvent', {
            type,
            x,
            y,
            button: type === 'mouseMoved' ? 'none' : 'left',
            buttons: 0,
            clickCount: 1,
        });
    return {
        eval: eval2,
        waitFor,
        mouse,
        navigate: (url) => send('Page.navigate', { url }),
        boot: async (url) => {
            await send('Page.navigate', { url });
            await waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000, label: 'tab B booted' });
            // tab B runs its own dev bundle mint against the shared IDB,
            // let it land so its closing refreshPages/status can't race the checks
            await waitFor('__lit.pages.length > 100', { timeout: 120000, label: 'tab B bundle landed' });
        },
        close: () => bsend('Target.closeTarget', { targetId }).then(() => ws.close()),
    };
}

let tabB = null;
try {
    await driver.boot(BASE, { bundle: true });
    const L = (e) => driver.eval(`window.__lit.${e}`);

    check('presence hook exists', await driver.eval(`typeof __lit.presence === 'function'`));
    const self = await L('presence().self');
    check('self identity: cute name + hue', !!self && /^[a-z]+-[a-z]+$/.test(self.name) && typeof self.hue === 'number', JSON.stringify(self));
    check('no peers when alone', (await L('presence().peers.length')) === 0);
    check('no ghost DOM when alone', (await driver.eval(`document.querySelectorAll('.peer').length`)) === 0);

    // Move A's mouse over the canvas, a now broadcasts at ~20Hz and
    // keeps a last-sent cursor for hello replays.
    const [cx, cy] = await driver.eval(
        `(() => { const r = document.querySelector('canvas').getBoundingClientRect(); return [r.left, r.top]; })()`,
    );
    await driver.mouse('mouseMoved', cx + 200, cy + 200);
    await driver.mouse('mouseMoved', cx + 260, cy + 240);
    await elapse(150, 'cursor sends are throttled (~20Hz) — let the last move go out before B says hello');

    // Tab B boots, sends 'hello', a replays its last cursor.
    tabB = await openTab();
    await tabB.boot(BASE);
    const bSees = await tabB
        .waitFor(`__lit.presence().peers.length > 0`, { timeout: 15000, label: 'B sees A' })
        .then(() => true)
        .catch(() => false);
    check('tab B sees a peer', bSees, JSON.stringify(await tabB.eval(`__lit.presence().peers`)));
    const rec = await tabB.eval(`__lit.presence().peers[0] ?? null`);
    check(
        'peer record shape {id,name,hue,page,x,y}',
        !!rec &&
            typeof rec.id === 'string' &&
            /^[a-z]+-[a-z]+$/.test(rec.name ?? '') &&
            typeof rec.hue === 'number' &&
            typeof rec.page === 'string' &&
            typeof rec.x === 'number' &&
            typeof rec.y === 'number',
        JSON.stringify(rec),
    );
    check('the peer is tab A', rec?.id === self?.id, `${rec?.id} vs ${self?.id}`);
    check('peer is on A’s page', rec?.page === (await L('pageId')), `${rec?.page} vs ${await L('pageId')}`);

    // The ghost is painted: a .peer div translated to the cursor's
    // screen position, wearing the peer's name.
    const ghost = await tabB
        .waitFor(`!!document.querySelector('.peer')`, { timeout: 8000, label: 'ghost DOM' })
        .then(() =>
            tabB.eval(`(() => {
                const el = document.querySelector('.peer');
                return {
                    name: el.querySelector('.peername')?.textContent,
                    transform: el.style.transform,
                };
            })()`),
        )
        .catch(() => null);
    check('ghost cursor painted in tab B', !!ghost && ghost.name === rec?.name, JSON.stringify(ghost) + ' ' +
        JSON.stringify(await tabB.eval(`({ bPage: __lit.pageId, peers: __lit.presence().peers.map(p => ({ page: p.page, x: p.x, y: p.y })) })`)));

    // Typing variant: A stamps 'typing', repost() carries it on the
    // last cursor without a move; B's ghost swaps arrow → I-beam and
    // the name chip gains ✎.
    await driver.eval(`__lit.presencePoke({act:'typing'})`);
    const typed = await tabB
        .waitFor(
            `(__lit.presence().peers[0]||{}).act === 'typing' && !!document.querySelector('.peeribeam')`,
            { timeout: 8000, label: 'typing variant' },
        )
        .then(() => true)
        .catch(() => false);
    check('typing act → I-beam variant in tab B', typed, JSON.stringify(await tabB.eval(`__lit.presence().peers[0]`)));
    check('✎ badge on typing peer', (await tabB.eval(`document.querySelector('.peername')?.textContent ?? ''`)).includes('✎'));

    // Clears back to the arrow variant.
    await driver.eval(`__lit.presencePoke({act:undefined})`);
    await tabB
        .waitFor(`(__lit.presence().peers[0]||{}).act === undefined && !document.querySelector('.peeribeam')`, { timeout: 8000, label: 'act clears' })
        .catch(() => {});
    check('act clear → arrow returns', (await tabB.eval(`!document.querySelector('.peeribeam')`)));

    // Bot badge: the agent-channel flag rides identity, not motion.
    await driver.eval(`__lit.presencePoke({bot:true})`);
    await tabB
        .waitFor(`(__lit.presence().peers[0]||{}).bot === true`, { timeout: 8000, label: 'bot flag' })
        .catch(() => {});
    check('🤖 badge on bot-flagged peer', (await tabB.eval(`document.querySelector('.peername')?.textContent ?? ''`)).includes('🤖'));
    await driver.eval(`__lit.presencePoke({bot:false})`);

    // B moves, a sees B come online as a peer.
    await tabB.mouse('mouseMoved', 300, 300);
    await tabB.mouse('mouseMoved', 340, 320);
    const aSees = await driver
        .waitFor(`__lit.presence().peers.length > 0`, { timeout: 15000, label: 'A sees B' })
        .then(() => true)
        .catch(() => false);
    check('tab A sees tab B after B moves', aSees);
    const bSelf = await tabB.eval(`__lit.presence().self`);
    check(
        'A’s peer record is B’s self',
        (await L(`presence().peers[0]?.id`)) === bSelf?.id,
        `${await L(`presence().peers[0]?.id`)} vs ${bSelf?.id}`,
    );

    // Page filter: B switches to another page; A keeps the record but
    // the ghost DOM empties (peers on other pages don't paint).
    await tabB.eval(`__lit.openPage('zz-presence-b')`, true); // any other page; a scratch name can't race the dev mint
    await tabB.waitFor(`__lit.pageId !== ${JSON.stringify(await L('pageId'))}`, { timeout: 15000 });
    await tabB.mouse('mouseMoved', 320, 310);
    await driver.waitFor(
        `__lit.presence().peers.length > 0 && __lit.presence().peers[0].page !== __lit.pageId`,
        { timeout: 15000, label: 'B on another page' },
    );
    check(
        'ghost hidden when peer is on another page',
        (await driver.eval(`document.querySelectorAll('.peer').length`)) === 0,
    );

    // Expiry: B goes quiet, its record dies ~3s after the last move.
    const expired = await driver
        .waitFor(`__lit.presence().peers.length === 0`, { timeout: 8000, label: 'peer expires' })
        .then(() => true)
        .catch(() => false);
    check('peer expires after ~3s silence', expired);

    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347/i.test(e));
    if (errs.length) console.log('CONSOLE ERRORS:', errs.slice(0, 3));
} finally {
    if (tabB) await tabB.close().catch(() => {});
    driver.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
