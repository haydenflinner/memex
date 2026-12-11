// The keeper operator activity dashboard end to end: the static page
// carries no data, a wrong/absent token is a 404, and real typed input
// plus a real button press connects the browser to the tokened JSON.
//
//     node e2e/hostactivity_try.js
import { Driver } from './drive.js';
import { freePort } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const port = await freePort();
const keeper = await startKeeper(relay.url, { http: `127.0.0.1:${port}`, env: { KEEPER_ADMIN_TOKEN: 'e2e-activity-token' } });
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const d = await Driver.launch();
const base = `http://127.0.0.1:${port}`;

try {
    const noauth = await fetch(`${base}/__admin/activity.json`);
    ok('the JSON endpoint refuses a missing token as 404', noauth.status === 404, String(noauth.status));
    const wrong = await fetch(`${base}/__admin/activity.json`, { headers: { 'x-admin-token': 'wrong' } });
    ok('the JSON endpoint refuses a wrong token as 404', wrong.status === 404, String(wrong.status));

    await d.navigate(`${base}/__admin/activity`);
    await d.waitFor(`document.title === 'keeper activity' && !!document.querySelector('#tok')`, { timeout: 10000, label: 'the operator page opens' });
    ok('the dashboard shell opens without data embedded', !(await d.eval(`document.body.textContent.includes('"persons"')`, true)));
    await d.clickEl('#tok');
    await d.typeKeys('e2e-activity-token');
    await d.clickEl('#go');
    await d.waitFor(`!document.querySelector('#out').hidden && document.querySelector('#raw').textContent.includes('"persons"')`, { timeout: 10000, label: 'typed token connects the dashboard' });
    const text = await d.eval(`document.body.textContent`, true);
    ok('real input reveals live keeper counters', text.includes('persons') && text.includes('served chunk bytes') && text.includes('updated'), text.slice(0, 180));
    ok('the dashboard says what the evidence is', text.includes('transport evidence') && text.includes('not visible to ordinary users'));
} catch (e) {
    results.push(`FAIL threw — ${e instanceof Error ? e.message : e}`);
} finally {
    for (const r of results) console.log(r);
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    await d.close().catch(() => {});
    keeper.stop();
    relay.stop();
    process.exit(fails ? 1 : 0);
}
