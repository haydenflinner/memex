import { Driver } from '../drive.js';
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
await d.navigate('https://nina.family/');
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
await new Promise(r=>setTimeout(r,8000));
console.log(JSON.stringify(await d.eval('Object.keys(__lit).sort()', true)));
console.log('heaps:', JSON.stringify(await d.eval('(async()=> typeof __lit.wasmHeaps==="function" ? await __lit.wasmHeaps() : __lit.wasmHeapMB?.())()', true)));
await d.close().catch(()=>{}); process.exit(0);
