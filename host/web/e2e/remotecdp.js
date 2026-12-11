// A tab on a browser on ANOTHER machine, reached through its CDP port
// (voice_lan_try.js, screen_lan_try.js). The remote browser loads the
// same origin as the local one through a tunnel; see voice_lan_try.js.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// A tab on the remote browser's CDP port, in a fresh browser context
/// (its own storage, so a person left by an earlier run never leaks in):
/// eval + waitFor, like Driver.
export async function remoteTab(port, url) {
    const v = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
    const ws = new WebSocket(v.webSocketDebuggerUrl);
    await new Promise((r, j) => ((ws.onopen = r), (ws.onerror = j)));
    let id = 0;
    const pend = new Map();
    const errors = [];
    const logs = [];
    ws.onmessage = (m) => {
        const d = JSON.parse(m.data);
        if (d.id && pend.has(d.id)) (pend.get(d.id)(d), pend.delete(d.id));
        else if (d.method === 'Runtime.exceptionThrown') errors.push(d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text);
        else if (d.method === 'Runtime.consoleAPICalled') {
            const line = d.params.args?.map((x) => x.value ?? x.description ?? '').join(' ') ?? '';
            if (/^\[(wire|hub|rtc|call|media)\]/.test(line)) logs.push(`${new Date().toISOString().slice(11, 23)} ${line}`.slice(0, 300));
        }
    };
    const send = (method, params = {}, sessionId) => new Promise((r) => { const i = ++id; pend.set(i, r); ws.send(JSON.stringify({ id: i, method, params, sessionId })); });
    const ctx = (await send('Target.createBrowserContext')).result.browserContextId;
    const target = (await send('Target.createTarget', { url, browserContextId: ctx })).result.targetId;
    const sid = (await send('Target.attachToTarget', { targetId: target, flatten: true })).result.sessionId;
    await send('Runtime.enable', {}, sid);
    const evalr = async (expr, awaitPromise = false, timeout = 30000) => {
        const r = await send('Runtime.evaluate', { expression: expr, awaitPromise, returnByValue: true, timeout }, sid);
        const ex = r.result?.exceptionDetails;
        if (ex) throw new Error(ex.exception?.description ?? ex.text);
        return r.result?.result?.value;
    };
    return {
        errors,
        logs,
        eval: evalr,
        async waitFor(expr, { timeout = 30000, label = expr } = {}) {
            const t0 = Date.now();
            while (Date.now() - t0 < timeout) {
                try { if ((await evalr(`!!(${expr})`, true, 10000)) === true) return; } catch { /* page still booting */ }
                await sleep(250);
            }
            throw new Error(`remote: timed out waiting for ${label}`);
        },
        /// A PNG of the remote page, base64.
        shot: async () => (await send('Page.captureScreenshot', { format: 'png' }, sid)).result?.data ?? null,
        close: async () => { await send('Target.disposeBrowserContext', { browserContextId: ctx }); ws.close(); },
    };
}

