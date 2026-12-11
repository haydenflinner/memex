// Milestone 2b add-path spike: sharing a page roster compiles the member add
// into one ordered MLS commit, and the added browser joins from its welcome.
// r[verify mls.group-protocol] r[verify mls.device-per-member] r[verify mls.delivery-order]
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve, freePort } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const httpPort = await freePort();
const keeper = await startKeeper(relay.url, { http: `127.0.0.1:${httpPort}` });
process.env.LIT_DEV_KEEPER_HTTP = `http://127.0.0.1:${httpPort}`;
const { base, close } = await serve();
const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
const results = [];
const ok = (n, c, d = '') => results.push(`${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${d}`}`);
const js = JSON.stringify;
const N = (x) => `__lit.network()${x}`;
let A, B;
try {
    [A, B] = await Promise.all([Driver.launch(), Driver.launch()]);
    for (const d of [A, B]) await d.boot(url);
    for (const d of [A, B]) await d.waitFor(N('.connected'), { timeout: 120000, label: 'linked' });
    for (const [d, n] of [[A, 'alice'], [B, 'bob']]) {
        await d.eval(N(`.create(${js(n)})`), true);
        const err = await d.eval(N(`.claim(${js(n)})`), true);
        if (err) throw new Error(err);
    }
    const pb = await B.eval(N('.person'), true);
    const published = await B.eval(
        `(async()=>{
            const wk=await __lit.mod('webkey');
            await wk.ensureWebKey();
            await wk.publishWebKey(__lit.channels,__lit.network().hub,'bob');
            const mls=await __lit.mod('mls');
            window.mls=mls;
            window.mc=await mls.newMlsClient(__lit.network().person+':bob-browser');
            const kp=window.mc.keyPackage();
            await mls.publishMlsKeyPackage(__lit.network().hub,'bob',kp);
            return {kp:kp.length,person:__lit.network().person};
        })()`, true, 60000);
    ok('bob publishes an authenticated MLS key package', published?.kp > 100, js(published));

    await A.openPage('mls-roster-page');
    const local = await A.eval('__lit.doc.id', true);
    await A.waitFor(`!!${N(`.rosterOf(${js(local)})`)}`, { timeout: 60000, label: 'page roster' });
    const roster = await A.eval(N(`.rosterOf(${js(local)})`), true);
    await A.eval(N(`.share('@bob','write')`), true, 90000);
    await A.waitFor(N(`.members().some((m)=>m.label==='@bob'&&m.role==='write')`), { timeout: 60000, label: 'bob roster member' });
    ok('the roster chain gains bob as a writer', true);
    // The exact group id is inside the welcome; hasGroup is checked by scanning
    // the keeper log group because the roster map is deliberately private.
    const rows = execFileSync('sqlite3', [join(keeper.dir, 'keeper.db'), 'select hex(group_id),seq,epoch,kind from mls_handshakes order by seq'], { encoding: 'utf8' }).trim();
    ok('sharing compiled to exactly one ordered MLS add commit', rows.split('\n').length === 1 && rows.includes('|1|0|commit'), rows);
    const gidHex = rows.split('|')[0];
    const gidB64 = Buffer.from(gidHex, 'hex').toString('base64');
    await B.waitFor(`window.mc.hasGroup(window.mls.b64ToBytes(${js(gidB64)}))`, { timeout: 60000, label: 'bob joins MLS group' });
    ok('the added roster member joins the derived MLS group from the welcome', true);
    const errors = await B.eval(`window.mls.mlsErrors()`, true);
    ok('bob records no MLS processing error', !errors?.length, js(errors));
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 700));
}
for (const r of results) console.log(r);
for (const d of [A, B]) if (d) await d.close().catch(() => {});
await close(); keeper.stop(); relay.stop();
const fails = results.filter((r) => r.startsWith('FAIL')).length;
if (!fails) console.log('all green');
process.exit(fails ? 1 : 0);
