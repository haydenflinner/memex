// Soak the REAL nina.family with nina-235x open. Production build,
// default room, headed-class conditions. Reports JS heap + doc/DOM
// counts every 30s; renderer RSS is sampled externally via ps.
import { Driver } from '../drive.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
const target = process.env.LIT_TARGET ?? 'https://nina.family/#/nina-235x';
await d.navigate(target);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
console.log('prod up:', target);

const t0 = Date.now();
for (let i = 0; i < 22; i++) {
    const v = await d
        .eval(`(() => ({js:+(performance.memory.usedJSHeapSize/1e6).toFixed(0), dom:document.getElementsByTagName('*').length, page:__lit.shelf?.names?.[__lit.pageId] ?? __lit.pageId, status:__lit.status}))()`, true)
        .catch((e) => ({ err: String(e).slice(0, 100) }));
    console.log(`t+${Math.round((Date.now() - t0) / 1000)}s`, JSON.stringify(v));
    await sleep(30000);
}
await d.close().catch(() => {});
process.exit(0);
