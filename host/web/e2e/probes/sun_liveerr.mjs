// extract the full live-eval compileError for the pages that show
// `live: ×` pills. Wicki, treepos-0, tour, tidy-tables, tidy-tables-prql
import { Driver } from '../drive.js';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(900);
    for (const name of ['wicki', 'treepos-0', 'tour', 'tidy-tables', 'tidy-tables-prql']) {
        await ev(`__lit.openPage(${JSON.stringify(name)})`);
        await d.waitFor(`__lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000 });
        if (await ev('__lit.game.on()')) await ev('__lit.game.stop()');
        await sleep(1200);
        console.log(`\n=== ${name} — status: ${JSON.stringify(await ev('__lit.status'))}`);
        // liveProbe on the page's own source — near enough to catch the error site
        const src = await ev(`__lit.cards.filter(c => c.kind === 'code').map(c => c.text).join('\\n\\n')`);
        const rep = await ev(`__lit.evalClient.liveProbe(${JSON.stringify('')} + ${JSON.stringify('')})`).catch(() => null);
        const out = await ev(`__lit.evalClient.liveProbe(${JSON.stringify(src ? '' : '')})`).catch(() => null);
        // do it properly in one eval:
        const r = await ev(`__lit.evalClient.liveProbe(${JSON.stringify(src)}).then(s => s).catch(e => 'ERR ' + e.message)`);
        try {
            const j = JSON.parse(r);
            console.log('  compileError:', JSON.stringify(j.compileError)?.slice(0, 800));
        } catch {
            console.log('  probe raw:', String(r).slice(0, 400));
        }
    }
} catch (e) {
    console.log('FAIL', e.message);
} finally {
    await d.close();
}
