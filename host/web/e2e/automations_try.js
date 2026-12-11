// The automations page: page-authored arrangements drive host-exposed
// capabilities. The browser boundary is instrumented (Notification,
// window.print, navigator.share) while arming and triggering use real
// input, and the media watcher's trigger is an ordinary page write of
// the shape a synced second device would make.
// Usage: node e2e/automations_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
let fails = 0;
const check = (label, ok, detail = '') => {
    if (!ok) fails++;
    console.log(`${ok ? 'ok' : 'FAIL'} ${label}${ok ? '' : `: ${detail}`}`);
};
try {
    await driver.boot(BASE);
    await driver.openPage('automations', { listed: true });
    await driver.waitFor(`[...document.querySelectorAll('.jscard')].some(e => e.textContent.includes('notify when done'))`, {
        timeout: 30000,
        label: 'arrangement card face',
    });
    check('the arrangement runner is page content and paints its face', true);

    await driver.eval(`(() => {
      window.__notes = [];
      window.__printed = 0;
      window.__shared = [];
      window.print = () => { window.__printed++; };
      class N {
        static permission = 'granted';
        static requestPermission() { return Promise.resolve('granted'); }
        constructor(title, opts) { window.__notes.push({ title, body: opts?.body ?? '', tag: opts?.tag ?? '' }); }
      }
      Object.defineProperty(window, 'Notification', { value: N, configurable: true });
      Object.defineProperty(navigator, 'share', { value: (data) => { window.__shared.push(data); return Promise.resolve(); }, configurable: true });
      return true;
    })()`, true);

    const clickButton = async (frac, label) => {
        const r = await driver.eval(`(() => { const e=[...document.querySelectorAll('.jscard.clicks')].find(x=>x.textContent.includes('notify when done')); if(!e) return null; const b=e.getBoundingClientRect(); return {x:b.left+b.width*${frac},y:b.top+b.height*0.09}; })()`, true);
        if (!r) throw new Error('no clickable arrangement card');
        await driver.click(r.x, r.y);
        await driver.waitFor(`window.__lit && document.body.textContent.includes(${JSON.stringify(label)})`, { timeout: 8000, label }).catch(() => {});
    };

    await clickButton(0.08, 'notify arrangement armed');
    await driver.waitFor(`window.__notes.length > 0`, { timeout: 8000, label: 'notification fired' });
    check('deadline trigger fired a browser notification', true);

    await clickButton(0.32, 'print arrangement armed');
    await driver.waitFor(`window.__printed > 0`, { timeout: 8000, label: 'print opened' });
    check('deadline trigger opened the print path', true);

    await clickButton(0.56, 'share arrangement armed');
    await driver.waitFor(`window.__shared.length > 0`, { timeout: 8000, label: 'share fired' });
    check('deadline trigger completed the share action', true);

    const reset = await driver.eval(`(() => {
      const c = __lit.doc.cards().find((x) => x.text.startsWith('media_control'));
      if (!c) return 'missing';
      const next = c.text.replace(/done\s*=\s*yes/, 'done = no');
      if (next !== c.text) {
        __lit.doc.spliceCard(c.id, 0, c.text.length, next);
        __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards();
      }
      return 'ok';
    })()`, true);
    check('media_control starts undone even when the shared demo page has run before', reset === 'ok', reset);
    const journalBefore = Number(await driver.eval(`__lit.doc.cards().find((x) => x.text.startsWith('arrangement_journal'))?.text.length ?? 0`, true));

    await clickButton(0.82, 'media arrangement armed');
    const edited = await driver.eval(`(() => {
      const c = __lit.doc.cards().find((x) => x.text.startsWith('media_control'));
      if (!c) return 'missing';
      const at = c.text.indexOf('done = no');
      __lit.doc.spliceCard(c.id, at, 9, 'done = yes');
      __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards();
      return 'ok';
    })()`, true);
    check('media_control accepts the same write a synced second device makes', edited === 'ok', edited);
    await driver.waitFor(`window.__notes.some((n) => n.tag === 'arrangement-media-demo')`, { timeout: 10000, label: 'media watcher fired' });
    check('synced page-write trigger fired the media arrangement', true);
    const journal = await driver.waitFor(`(() => {
      const t = __lit.doc.cards().find((x) => x.text.startsWith('arrangement_journal'))?.text ?? '';
      return t.slice(${journalBefore}).includes('media trigger fired') ? t : false;
    })()`, { timeout: 10000, label: 'journal records this run' }).catch(() => '');
    check('the arrangement journal records the run', /media trigger fired/.test(journal), journal.slice(-500));
    const guided = await driver.waitFor(`(() => {
      const t = __lit.doc.cards().find((x) => x.text.startsWith('guided_setup'))?.text ?? '';
      return t.includes('step = done') ? t : false;
    })()`, { timeout: 8000, label: 'guided setup completes' }).catch(() => '');
    check('guided setup returns the user with a completion state', /step = done/.test(guided) && guided.includes('second-device step is complete'), guided.slice(0, 400));
    const vids = await driver.eval(`document.querySelectorAll('video').length`, true);
    check('the forkable instance carries demo videos', vids >= 2, String(vids));
} catch (e) {
    check('run completed', false, String(e?.stack ?? e));
} finally {
    await driver.close().catch(() => {});
    closeVite();
}
process.exit(fails ? 1 : 0);
