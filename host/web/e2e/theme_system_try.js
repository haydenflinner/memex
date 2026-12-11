/** The theme follows the system's light or dark mode. The test flips
 *  the emulated `prefers-color-scheme` (CDP Emulation.setEmulatedMedia)
 *  and checks that the computed colours change with no reload: the
 *  chrome tokens, the reading bar, a code card, the paper. Light and
 *  Dark are stored choices that beat the OS; System follows it again.
 *  The splash paints the OS scheme before the app boots, and the
 *  landing quiz follows it too.
 *
 *    node e2e/theme_system_try.js            (boots its own vite)
 *    LIT_BASE=http://127.0.0.1:5194/ node e2e/theme_system_try.js
 */
// r[verify app.theme.system]
// r[verify app.theme.live]
// r[verify app.theme.choice]
// r[verify app.theme.reach]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LIT_BASE
    ? { base: process.env.LIT_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const ok = (cond, label, detail = '') => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}${detail ? ` — ${detail}` : ''}`); }
};

const scheme = (d, value) => d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value }] });

/// Relative luminance of a computed `rgb(...)` colour, 0 (black) to 1.
const LUM = `const lum = (c) => { const m = String(c).match(/[\\d.]+/g); if (!m) return -1; const [r, g, b] = m.slice(0, 3).map((v) => { v = Number(v) / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };`;

/// What the page shows now: the theme attribute and the computed
/// colours a reader sees.
const look = (d) =>
    d.eval(`(() => { ${LUM}
        const css = getComputedStyle(document.documentElement);
        const bar = document.querySelector('.readbar');
        const code = document.querySelector('.card .cm-content');
        const paper = __lit.paper();
        return {
            theme: document.documentElement.dataset.theme,
            pref: __lit.themePref,
            stored: localStorage.getItem('literate:theme'),
            bg: css.getPropertyValue('--bg').trim(),
            text: css.getPropertyValue('--text').trim(),
            scheme: css.colorScheme,
            bar: bar ? getComputedStyle(bar).backgroundColor : null,
            barLum: bar ? lum(getComputedStyle(bar).backgroundColor) : -1,
            barTextLum: bar ? lum(getComputedStyle(bar).color) : -1,
            codeLum: code ? lum(getComputedStyle(code).color) : -1,
            paperLum: lum('rgb(' + paper.slice(0, 3).join(',') + ')'),
            marker: window.__noReload === 1,
        };
    })()`);

const d = await Driver.launch({ reader: true });
try {
    // The splash's theme, read when the HTML is parsed and before the
    // app's module runs.
    await d.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `document.addEventListener('readystatechange', () => { if (document.readyState === 'interactive' && !window.__splashTheme) window.__splashTheme = document.documentElement.dataset.theme; });`,
    });
    await scheme(d, 'dark');
    await d.boot(BASE);
    ok((await d.eval(`window.__splashTheme`)) === 'dark', 'a fresh device on a dark OS: the splash paints dark before the app boots');
    let v = await look(d);
    ok(v.pref === 'system' && v.stored === null, `the choice is System and nothing is stored (${v.pref}, ${v.stored})`);
    ok(v.theme === 'dark' && v.scheme === 'dark', `System on a dark OS shows dark (${v.theme}, color-scheme ${v.scheme})`);

    // A page with a code card, so the code colours are on screen.
    const probe = `theme-probe-${Date.now() % 100000}`;
    await d.eval(`__lit.agentOp('goto', { page: ${JSON.stringify(probe)}, create: true })`, true);
    await d.eval(`__lit.agentOp('insert', { page: ${JSON.stringify(probe)}, kind: 'code', text: 'let x = 1 + 2' }).then(() => 1)`, true);
    await d.waitFor(`!!document.querySelector('.card .cm-content')`, { timeout: 20000, label: 'a code card' });
    await d.eval(`window.__noReload = 1`);
    const dark = await look(d);
    ok(dark.barLum >= 0 && dark.barLum < 0.1 && dark.barTextLum > 0.5, `the reading bar is dark with light text (${dark.bar})`);
    ok(dark.codeLum > 0.3, `code text is light on the dark sheet (luminance ${dark.codeLum.toFixed(2)})`);
    ok(dark.paperLum < 0.1, `the paper is dark (luminance ${dark.paperLum.toFixed(3)})`);

    // The OS switches to light: the app follows at once, no reload.
    await scheme(d, 'light');
    const light = await d.settle(`document.documentElement.dataset.theme`, (t) => t === 'light', { timeout: 5000 });
    ok(light === 'light', 'the OS turns light: the theme turns light with no reload');
    v = await look(d);
    ok(v.marker, 'the page did not reload');
    ok(v.bg !== dark.bg && v.text !== dark.text, `the chrome tokens change (--bg ${dark.bg} → ${v.bg}, --text ${dark.text} → ${v.text})`);
    ok(v.barLum > 0.5 && v.barTextLum < 0.2, `the reading bar turns light with dark text (${v.bar})`);
    ok(v.codeLum < dark.codeLum, `code text turns dark (luminance ${dark.codeLum.toFixed(2)} → ${v.codeLum.toFixed(2)})`);
    ok(v.paperLum > 0.9, `the paper turns light (luminance ${v.paperLum.toFixed(3)})`);
    ok(v.stored === null && v.pref === 'system', 'following the OS stores nothing');

    // Explicit Light beats a dark OS, and is stored for the device.
    await d.eval(`__lit.cmd.run('pref.theme.light')`);
    await scheme(d, 'dark');
    await new Promise((r) => setTimeout(r, 600));
    v = await look(d);
    ok(v.theme === 'light' && v.stored === 'light' && v.pref === 'light', `Light is stored and holds on a dark OS (${v.theme}, ${v.stored})`);

    // Explicit Dark beats a light OS.
    await d.eval(`__lit.cmd.run('pref.theme.dark')`);
    await scheme(d, 'light');
    await new Promise((r) => setTimeout(r, 600));
    v = await look(d);
    ok(v.theme === 'dark' && v.stored === 'dark', `Dark is stored and holds on a light OS (${v.theme}, ${v.stored})`);

    // The command menu lists the three choices and ticks the current one.
    const labels = await d.eval(`__lit.cmd.list().filter((c) => c.id.startsWith('pref.theme.')).map((c) => c.id + ' ' + c.label)`);
    ok(labels.length === 3 && labels.some((l) => l.startsWith('pref.theme.dark') && l.endsWith('✓')), `the menu offers System, Light and Dark (${labels.join(' | ')})`);

    // Back to System: it follows the OS again, live.
    await d.eval(`__lit.cmd.run('pref.theme.system')`);
    v = await look(d);
    ok(v.theme === 'light' && v.stored === 'system', `System again on a light OS shows light (${v.theme}, ${v.stored})`);
    await scheme(d, 'dark');
    ok((await d.settle(`document.documentElement.dataset.theme`, (t) => t === 'dark', { timeout: 5000 })) === 'dark', 'System follows the OS to dark again');

    // A reload keeps the choice: Light, on a dark OS, paints light from the splash on.
    await d.eval(`__lit.cmd.run('pref.theme.light')`);
    await d.boot(BASE);
    ok((await d.eval(`window.__splashTheme`)) === 'light' && (await d.eval(`document.documentElement.dataset.theme`)) === 'light', 'after a reload, the stored Light holds from the splash on');
    await d.eval(`__lit.cmd.run('pref.theme.system')`);
    // A worktree vite runs with no keeper or diff service and may serve
    // an older pkg-lite: those lines are the environment's, not the
    // theme's. Anything else thrown while switching fails the test.
    const errs = d.consoleErrors.filter((e) => !/^Failed to load resource|^\[wasm\] pkg(-lite)? is stale/.test(e));
    ok(errs.length === 0, 'no console errors while switching', errs.slice(0, 3).join(' | '));
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
} finally {
    await d.close();
}

// The landing quiz, on a first visit from a dark OS, is dark too.
const q = await Driver.launch({ reader: true, landing: true });
try {
    await q.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await scheme(q, 'dark');
    await q.navigate(BASE);
    await q.waitFor(`!!document.querySelector('.landing h1')`, { timeout: 60000, label: 'the quiz' });
    const lums = async () => q.eval(`(() => { ${LUM} const e = document.querySelector('.landing'); const s = getComputedStyle(e); return [lum(s.backgroundColor), lum(s.color)]; })()`);
    const [bg, ink] = await lums();
    ok(bg < 0.1 && ink > 0.5, `the landing quiz is dark on a dark OS (ground ${bg.toFixed(3)}, text ${ink.toFixed(2)})`);
    await scheme(q, 'light');
    const [bg2] = await q.settle(`(() => { ${LUM} return [lum(getComputedStyle(document.querySelector('.landing')).backgroundColor)]; })()`, (r) => r[0] > 0.5, { timeout: 5000 });
    ok(bg2 > 0.5, `the landing quiz turns light with the OS (ground ${bg2.toFixed(3)})`);
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
} finally {
    await q.close();
    closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
