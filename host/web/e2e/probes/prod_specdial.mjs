import { Driver } from '../drive.js';
const d = await Driver.launch({});
const url = process.env.LIT_TARGET ?? 'https://nina.family/';
for (const round of ['first', 'second']) {
    await d.navigate(url);
    await new Promise(r => setTimeout(r, 25000));
    const marks = await d.eval(`(__lit?.joinMarks ?? []).map(m => m.stage + " " + Math.round(m.t)).join(" | ")`).catch(e => 'fail');
    console.log(`[${round}]`, marks);
}
await d.close().catch(() => {});
process.exit(0);
