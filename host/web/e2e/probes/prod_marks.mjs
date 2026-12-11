import { Driver } from '../drive.js';
const d = await Driver.launch({});
await d.navigate(process.env.LIT_TARGET ?? 'https://nina.family/');
await new Promise(r => setTimeout(r, 25000));
console.log('raw:', await d.eval(`JSON.stringify(__lit?.joinMarks)`).catch(e => 'fail'));
console.log('paths:', await d.eval(`JSON.stringify(__lit?.net?.().paths?.() ?? null)`).catch(() => 'n/a'));
await d.close().catch(() => {});
process.exit(0);
