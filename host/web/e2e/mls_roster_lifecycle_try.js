// Roster MLS lifecycle: adds, one-ciphertext group broadcast, and removal.
// The forward-secrecy checks deliberately deliver old/inflight ciphertext to
// the wrong member instead of relying only on correct fanout omission.
// r[verify mls.group-protocol] r[verify mls.broadcast] r[verify mls.device-per-member] r[verify mls.delivery-order]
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
const sql = (q) => execFileSync('sqlite3', [join(keeper.dir, 'keeper.db'), q], { encoding: 'utf8' }).trim();
const browsers = [];
let A, B, C;

async function person(d, name) {
    await d.boot(url);
    await d.waitFor(N('.connected'), { timeout: 120000, label: 'linked' });
    await d.eval(N(`.create(${js(name)})`), true);
    const err = await d.eval(N(`.claim(${js(name)})`), true);
    if (err) throw new Error(err);
    return d.eval(N('.person'), true);
}
async function publishKey(d, name) {
    return d.eval(
        `(async()=>{
            const wk=await __lit.mod('webkey');
            await wk.ensureWebKey();
            await wk.publishWebKey(__lit.channels,__lit.network().hub,${js(name)});
            const mls=await __lit.mod('mls');
            window.mls=mls;
            window.mc=await mls.newMlsClient(__lit.network().person+':'+${js(name)}+'-browser');
            const kp=window.mc.keyPackage();
            await mls.publishMlsKeyPackage(__lit.network().hub,${js(name)},kp);
            return kp.length;
        })()`, true, 60000);
}
const hasText = (d, text) => `window.mls.mlsInbox().some((m)=>m.text===${js(text)})`;
const errCount = (d) => d.eval(`window.mls.mlsErrors().length`, true);

try {
    [A, B, C] = await Promise.all([Driver.launch(), Driver.launch(), Driver.launch()]);
    browsers.push(A, B, C);
    const pa = await person(A, 'alice'), pb = await person(B, 'bob'), pc = await person(C, 'carol');
    ok('bob and carol publish authenticated key packages', (await publishKey(B, 'bob')) > 100 && (await publishKey(C, 'carol')) > 100);
    for (const d of [B, C]) await d.eval(`(async()=>{const mls=await __lit.mod('mls');window.probeFired=[];mls.onMlsApplication((m)=>window.probeFired.push(m.text.slice(0,60)));})()`, true);

    await A.openPage('mls-lifecycle-page');
    const local = await A.eval('__lit.doc.id', true);
    await A.waitFor(`!!${N(`.rosterOf(${js(local)})`)}`, { timeout: 60000, label: 'page roster' });
    const roster = await A.eval(N(`.rosterOf(${js(local)})`), true);
    await A.eval(N(`.share('@bob','write')`), true, 90000);
    await A.waitFor(N(`.members().some((m)=>m.label==='@bob'&&m.role==='write')`), { timeout: 60000, label: 'bob member' });
    let rows = sql('select hex(group_id),seq,epoch,kind from mls_handshakes order by seq');
    const gidB64 = Buffer.from(rows.split('|')[0], 'hex').toString('base64');
    await B.waitFor(`window.mc.hasGroup(window.mls.b64ToBytes(${js(gidB64)})) && Number(window.mc.epoch(window.mls.b64ToBytes(${js(gidB64)})))===1`, { timeout: 60000, label: 'bob epoch one' });
    ok('bob joins at epoch one through the roster add', true);

    const before = `before carol joined ${Date.now()}`;
    const b0 = await A.eval(N(`.mlsBroadcast(${js(before)})`), true, 60000);
    await B.waitFor(hasText(B, before), { timeout: 60000, label: 'bob reads pre-carol broadcast' });
    ok('one ciphertext is replicated to the initial member', b0?.recipients === 1 && typeof b0?.ciphertext === 'string', js(b0));

    await A.eval(N(`.share('@carol','write')`), true, 90000);
    await A.waitFor(N(`.members().some((m)=>m.label==='@carol'&&m.role==='write')`), { timeout: 60000, label: 'carol member' });
    for (const [d, name] of [[B, 'bob'], [C, 'carol']]) {
        await d.waitFor(`window.mc.hasGroup(window.mls.b64ToBytes(${js(gidB64)})) && Number(window.mc.epoch(window.mls.b64ToBytes(${js(gidB64)})))===2`, { timeout: 60000, label: `${name} epoch two` });
    }
    ok('bob and carol both reach epoch two', true);

    // Forward secrecy for the add boundary: deliberately replay the pre-add
    // ciphertext to Carol. MLS must not open a message from before her epoch.
    const carolErrs0 = await errCount(C);
    await A.eval(
        `(async()=>{const mls=await __lit.mod('mls');await mls.sendMlsMessage(__lit.network().hub,${js(pc)},'app',mls.b64ToBytes(${js(gidB64)}),mls.b64ToBytes(${js(b0.ciphertext)}));})()`,
        true, 60000);
    await C.waitFor(`window.mls.mlsErrors().length > ${carolErrs0}`, { timeout: 60000, label: 'carol rejects pre-add ciphertext' });
    ok('carol cannot read a ciphertext from before she joined', !(await C.eval(hasText(C, before), true)));

    const inside = `one group ciphertext for two members ${Date.now()}`;
    const gate = await A.eval(N('.mlsDebug()'), true);
    const b1 = await A.eval(N(`.chat(${js(inside)})`), true, 60000);
    if (!b1) throw new Error(`chat send took no MLS path — gate=${JSON.stringify(gate)}`);
    const chatHas = (d) => `(() => { const l = ${N('.chatLog()')}?.[${js(roster)}] ?? []; return l.some((m) => m.text === ${js(inside)}); })()`;
    try {
        await B.waitFor(chatHas(B), { timeout: 60000, label: 'bob reads group chat broadcast' });
        await C.waitFor(chatHas(C), { timeout: 60000, label: 'carol reads group chat broadcast' });
    } catch (e) {
        const ev = async (d, x) => await d.eval(x, true).catch((err) => `err:${String(err).slice(0, 120)}`);
        results.push(`diag b1: recipients=${b1?.recipients} group=${b1?.group ?? 'none'}`);
        results.push(`diag gate: ${JSON.stringify(gate)}`);
        results.push(`diag bobProbe: ${JSON.stringify(await ev(B, 'window.probeFired ?? "missing"'))}`);
        results.push(`diag carolProbe: ${JSON.stringify(await ev(C, 'window.probeFired ?? "missing"'))}`);
        results.push(`diag bobInbox: ${JSON.stringify(await ev(B, 'window.mls.mlsInbox().map((m)=>m.text.slice(0,70))'))}`);
        results.push(`diag bobErrs: ${JSON.stringify(await ev(B, 'window.mls.mlsErrors()'))}`);
        results.push(`diag bobChatKeys: ${JSON.stringify(await ev(B, 'Object.keys(__lit.network().chatLog())'))}`);
        results.push(`diag bobChatForRoster: ${JSON.stringify(await ev(B, N('.chatLog()') + '[' + js(roster) + '] ?? "absent"'))}`);
        throw e;
    }
    const copies1 = b1?.ciphertext ? sql(`select count(*) from posts where body like '%${b1.ciphertext}%'`).trim() : '0';
    ok('page chat sends one ciphertext to both members by transport replication', b1?.recipients === 2 && copies1 === '2', `recipients=${b1?.recipients} copies=${copies1} ret=${js(b1)?.slice(0, 200)}`);

    await A.eval(N(`.unshareDirect('p:${pb}')`), true, 90000);
    await A.waitFor(`!(${N(`.view(${js(roster)})?.members.some((m)=>m.principal===${js('p:' + pb)})`)})`, { timeout: 60000, label: 'bob removed from roster' });
    rows = sql('select seq,epoch,kind from mls_handshakes order by seq');
    ok('roster removal compiles to the third ordered MLS commit', rows.includes('3|2|commit'), rows.replace(/\n/g, ';'));
    await C.waitFor(`Number(window.mc.epoch(window.mls.b64ToBytes(${js(gidB64)})))===3`, { timeout: 60000, label: 'carol epoch three' });
    ok('remaining member processes the remove commit and reaches epoch three', true);

    const after = `after bob removal ${Date.now()}`;
    const b2 = await A.eval(N(`.mlsBroadcast(${js(after)})`), true, 60000);
    await C.waitFor(hasText(C, after), { timeout: 60000, label: 'carol reads post-removal broadcast' });
    ok('correct fanout after removal reaches only carol', b2?.recipients === 1, js(b2));
    // The adversarial/inflight case: even when Bob is handed the same ciphertext
    // bytes, his removed leaf must not open them.
    const bobErrs0 = await errCount(B);
    await A.eval(
        `(async()=>{const mls=await __lit.mod('mls');await mls.sendMlsMessage(__lit.network().hub,${js(pb)},'app',mls.b64ToBytes(${js(gidB64)}),mls.b64ToBytes(${js(b2.ciphertext)}));})()`,
        true, 60000);
    await B.waitFor(`window.mls.mlsErrors().length > ${bobErrs0}`, { timeout: 60000, label: 'bob rejects post-removal ciphertext' });
    ok('removed member cannot read subsequent group messages', !(await B.eval(hasText(B, after), true)));

    const posts = sql(`select coalesce(group_concat(body, char(10)), '') from posts`);
    ok('keeper stores no plaintext page-audience messages', !posts.includes(before) && !posts.includes(inside) && !posts.includes(after));
    ok('keeper visibly holds ciphertext, not plaintext', posts.includes(b1.ciphertext) && posts.includes(b2.ciphertext));
    const errors = await Promise.all([A, B, C].map((d) => d.eval(`window.mls?.mlsErrors?.() ?? []`, true)));
    ok('only the two deliberate replay rejection errors appear', errors[0].length === 0 && errors[1].length === 1 && errors[2].length === 1, js(errors).slice(0, 500));
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 700));
}
for (const r of results) console.log(r);
for (const d of browsers) await d.close().catch(() => {});
await close(); keeper.stop(); relay.stop();
const fails = results.filter((r) => r.startsWith('FAIL')).length;
if (!fails) console.log('all green');
process.exit(fails ? 1 : 0);
