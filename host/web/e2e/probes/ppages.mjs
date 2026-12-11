import { Driver } from '../drive.js';
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
await d.navigate('https://nina.family/');
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
await new Promise(r => setTimeout(r, 5000));
console.log(JSON.stringify(await d.eval('__lit.pages', true)));
console.log(JSON.stringify(await d.eval('__lit.shelf.names ? Object.values(__lit.shelf.names) : null', true)));
await d.close().catch(() => {});
process.exit(0);
