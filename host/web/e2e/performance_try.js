// Semantic performance recording: real input is captured into document
// data, re-performed through the live page, and a Mimas motion graphic
// follows an edit to the recording. Usage: node e2e/performance_try.js
import { Driver, eventually, elapse } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
let fails = 0;
const check = (label, ok, detail = '') => {
    if (!ok) fails++;
    console.log(`${ok ? 'ok' : 'FAIL'} ${label}${ok ? '' : `: ${detail}`}`);
};

async function pointIn(expr, fx, fy) {
    const p = await driver.eval(`(() => {
      const el = (${expr});
      if (!el) return null;
      el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      const r = el.getBoundingClientRect();
      const x = r.left + r.width * ${fx}, y = r.top + r.height * ${fy};
      const top = document.elementFromPoint(x, y);
      return { x, y, ok: !!top && (top === el || el.contains(top)), top: top?.tagName + '.' + top?.className, box: [r.left, r.top, r.width, r.height] };
    })()`, true);
    if (!p) throw new Error('missing element for click point');
    return p;
}

async function clickPoint(p, label) {
    if (!p.ok) throw new Error(`${label}: press would hit ${p.top} outside the card at ${JSON.stringify(p.box)}`);
    await driver.click(p.x, p.y);
}

async function allowCapIfAsked() {
    const p = await driver.eval(`(() => {
      const b = [...document.querySelectorAll('.readask button')].find((x) => x.textContent.trim() === 'Allow');
      if (!b) return null;
      const r = b.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`, true);
    if (p) {
        await driver.click(p.x, p.y);
        return true;
    }
    return false;
}

const consoleExpr = `[...document.querySelectorAll('.jscard')].find((e) => e.textContent.includes('● record'))`;
const targetExpr = `[...document.querySelectorAll('.jscard')].find((e) => e.textContent.includes('performance target'))`;
const saveText = `__lit.doc.cards().find((x) => x.kind === 'save' && x.text.split('\\n')[0].trim() === 'performance-input')?.text ?? ''`;

function markSum() {
    return driver.eval(`(() => {
      const rep = __lit.game.rep?.() ?? {};
      const eventRgb = [[52, 211, 153], [56, 189, 248], [167, 139, 250], [251, 191, 36]];
      return (rep.prims ?? [])
        .filter((p) => p.kind === 'line' && Array.isArray(p.stroke) && eventRgb.some((c) => p.stroke[0] === c[0] && p.stroke[1] === c[1] && p.stroke[2] === c[2]))
        .reduce((n, p) => n + Number(p.x ?? 0), 0);
    })()`, true);
}

try {
    await driver.boot(BASE);
    await driver.openPage('performance', { listed: true });
    await driver.waitFor(`!!(${consoleExpr}) && !!(${targetExpr})`, { timeout: 30000, label: 'performance console and target faces' });
    check('the recording console and target are page content', true);
    await driver.waitFor(`!__lit.gameLoad?.active`, { timeout: 30000, label: 'page load panel settled before input' });
    await driver.eval(`if (__lit.game.on()) __lit.game.stop()`, true);
    await driver.waitFor(`!__lit.game.on()`, { timeout: 8000, label: 'auto-started game overlay stopped before card input' });

    // Record real input: three target strikes. If this is a foreign copy,
    // answer the capability ask with a real click, then repeat the record press
    // because consent deliberately does not also perform the held action.
    let p = await pointIn(consoleExpr, 0.09, 0.09);
    await clickPoint(p, 'record');
    if (await allowCapIfAsked()) {
        p = await pointIn(consoleExpr, 0.09, 0.09);
        await clickPoint(p, 'record after consent');
    }
    await driver.waitFor(`document.body.textContent.includes('recording real input')`, { timeout: 8000, label: 'recording started' });
    check('real input recording starts from a trusted click', true);

    for (const [fx, fy] of [[0.28, 0.36], [0.55, 0.62], [0.76, 0.42]]) {
        const tp = await pointIn(targetExpr, fx, fy);
        await driver.mouse('mouseMoved', tp.x - 24, tp.y - 12);
        await driver.mouse('mouseMoved', tp.x, tp.y);
        await clickPoint(tp, 'target strike');
        await elapse(180, 'the recording needs distinct timestamps for three human-like strikes');
    }

    p = await pointIn(consoleExpr, 0.27, 0.09);
    await clickPoint(p, 'stop/write');
    const recorded = await driver.waitFor(`(() => { const t = ${saveText}; return t.includes(',click,') ? t : false; })()`, { timeout: 10000, label: 'recorded events written' });
    const clickRows = recorded.split('\n').filter((l) => l.includes(',click,'));
    check('the recording lands as rows in the save card', clickRows.length >= 3, `click rows ${clickRows.length}\n${recorded.slice(0, 700)}`);
    check('the input track exists as editable document data', recorded.startsWith('performance-input\nt,kind,x,y'), recorded.slice(0, 160));
    check('mouse movement is part of the recorded performance', recorded.includes(',pointermove,'), recorded.slice(0, 700));
    check('control-surface clicks are filtered out of the performance', !recorded.includes('stop/write') && !recorded.includes('● record'), recorded.slice(0, 700));

    const countBefore = await driver.eval(`(() => { const t = (${targetExpr})?.textContent ?? ''; return Number((t.match(/hits (\\d+)/) ?? [0, 0])[1]); })()`, true);
    check('the original performance really struck the target', countBefore >= 3, `hits ${countBefore}`);

    p = await pointIn(consoleExpr, 0.47, 0.09);
    await clickPoint(p, 'replay');
    const replayedCount = await eventually(async () => {
        const t = await driver.eval(`(${targetExpr})?.textContent ?? ''`, true);
        const n = Number((t.match(/hits (\d+)/) ?? [0, 0])[1]);
        return n >= clickRows.length ? n : false;
    }, { timeout: 12000, interval: 150 });
    check('replay re-performs the recorded clicks through the live page', !!replayedCount, `target hits after replay ${replayedCount}, wanted ${clickRows.length}`);

    await driver.eval(`__lit.game.start()`, true);
    await driver.waitFor(`!!(__lit.game.rep?.()?.prims ?? []).length`, { timeout: 10000, label: 'motion graphics frame' });
    await driver.waitFor(`!__lit.gameLoad?.active`, { timeout: 20000, label: 'motion game load panel settled' }).catch(() => {});
    const before = await markSum();
    check('Mimas graphics draw event markers from the input track', before > 0, `mark sum ${before}`);
    await driver.eval(`__lit.game.stop()`, true);
    await driver.waitFor(`!__lit.game.on()`, { timeout: 8000, label: 'game overlay stopped before timeline edit' });

    // The nonlinear-editor seed: click the first timeline row in the
    // console. That row is not a copy of the score; the press writes the
    // save-card row +250 ms. A fresh game session then reads the edited card.
    await driver.eval(`window.__perfBeforeEdit = (${saveText})`, true);
    p = await pointIn(consoleExpr, 0.08, 0.47);
    await clickPoint(p, 'timeline row edit');
    await driver.waitFor(`(() => { const t = ${saveText}; return t !== window.__perfBeforeEdit ? t : false; })()`, { timeout: 8000, label: 'timeline edit write' });
    await driver.eval(`__lit.game.start()`, true);
    await driver.waitFor(`!!(__lit.game.rep?.()?.prims ?? []).length`, { timeout: 10000, label: 'edited motion graphics frame' });
    await driver.waitFor(`!__lit.gameLoad?.active`, { timeout: 20000, label: 'edited game load panel settled' }).catch(() => {});
    const after = await eventually(async () => {
        const v = await markSum();
        return Math.abs(v - before) > 1 ? v : false;
    }, { timeout: 10000, interval: 200 });
    check('editing the recording moves the derived graphics', !!after, `marker x sum before ${before}, after ${await markSum()}`);
    const edited = await driver.eval(saveText, true);
    check('the edited performance remains inspectable document data', /^\d+,click,/m.test(edited), edited.slice(0, 700));
} catch (e) {
    check('run completed', false, String(e?.stack ?? e));
} finally {
    await driver.close().catch(() => {});
    closeVite();
}
process.exit(fails ? 1 : 0);
