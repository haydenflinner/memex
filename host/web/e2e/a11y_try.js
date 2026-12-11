// Accessibility E2E: a keyboard-only and screen-reader pass over the
// welcome page, with no pointer press until the end.
//   · Tab from the bare page moves focus into the app (no Edit toggle),
//     every keyboard focus draws the 2px --focus ring and is on screen.
//   · Tab reaches the lens tabs; Enter and SPC press them.
//   · every focusable control in the AX tree has a name with words; the
//     page is the main landmark, the rail a named region.
//   · a prose link over a bake is one Tab stop, named by its text.
//   · the polite live region says the status line once it settles.
//   · the command menu traps Tab and gives focus back to ☰ on Esc.
//   · a hypercard button card answers Enter with its click.
//   · an interactive picture's poke region takes focus and Enter presses
//     it; Tab leaves the picture.
//   · = and - zoom the sheet (browser zoom re-fits it instead).
//   · after a pointer press Tab is the Edit shortcut again, and
//     Shift+Tab still moves focus.
//
//   node e2e/a11y_try.js            (or LIT_BASE=http://… to reuse a vite)
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const SHIFT = 8;
// a picture with one `poke` region whose respond counts presses
const PAD = `struct Pad { taps: int }
impl Draw for Pad {
    fn draw(self) -> [Img] {
        [Img::Poke { on: "pad", at: (0px, 0px), children: [
            Img::Rect { x: 0px, y: 0px, w: 120px, h: 60px, fill: "#336699", stroke: "", stroke_w: 0px },
        ] }]
    }
}
impl Respond for Pad {
    fn respond(self, ev: LitEv) -> Pad {
        if ev.kind == Gesture::Down { return Pad { taps: self.taps + 1 } }
        self
    }
}
let pad = Pad { taps: 0 }`;

/// Chrome text under WCAG AA in the current theme: each text node's
/// colour, with its ancestors' opacity, over its composited ground.
/// 4.5:1 for text, 3:1 at 24px (18.66px bold) and up. Disabled
/// controls are exempt, as WCAG allows.
const CONTRAST_PROBE = (sel) => `(() => {
const parse = (c) => { const m = c.match(/rgba?\\(([^)]+)\\)/); if (!m) return null; const p = m[1].split(/[ ,/]+/).filter(Boolean).map(Number); return [p[0], p[1], p[2], p.length > 3 ? p[3] : 1]; };
const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
const cr = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
const over = (top, under) => { const a = top[3]; return [0,1,2].map(i => top[i] * a + under[i] * (1 - a)).concat(1); };
function bgOf(el) {
  const stack = [];
  for (let e = el; e; e = e.parentElement) {
    const cs = getComputedStyle(e);
    if (cs.backgroundImage !== 'none' && !cs.backgroundImage.startsWith('linear-gradient')) return null;
    const c = parse(cs.backgroundColor);
    if (c && c[3] > 0) { stack.push(c); if (c[3] >= 1) break; }
  }
  let base = parse(getComputedStyle(document.body).backgroundColor) || [255,255,255,1];
  for (let i = stack.length - 1; i >= 0; i--) base = over(stack[i], base);
  return base;
}
const roots = [...document.querySelectorAll(${JSON.stringify(sel)})];
const out = [];
const seen = new Set();
for (const root of roots) {
  const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n; (n = w.nextNode()); ) {
    const t = n.textContent.trim(); if (!t) continue;
    const el = n.parentElement; if (!el || seen.has(el)) continue; seen.add(el);
    if (el.closest('.sronly, [aria-hidden="true"], svg, canvas, :disabled, [aria-disabled="true"], .dead, .off')) continue;
    const r = el.getBoundingClientRect(); if (r.width < 1 || r.height < 1) continue;
    const cs = getComputedStyle(el);
    if (cs.visibility === 'hidden') continue;
    let op = 1; for (let e = el; e; e = e.parentElement) op *= Number(getComputedStyle(e).opacity);
    if (op < 0.05) continue;
    const fg0 = parse(cs.color); const bg = bgOf(el); if (!fg0 || !bg) continue;
    const fg = over([fg0[0], fg0[1], fg0[2], fg0[3] * op], bg);
    const ratio = cr(fg, bg);
    const size = parseFloat(cs.fontSize); const bold = Number(cs.fontWeight) >= 700;
    const large = size >= 24 || (bold && size >= 18.66);
    const need = large ? 3 : 4.5;
    if (ratio < need) out.push(\`\${ratio.toFixed(2)} need \${need} \${el.tagName.toLowerCase()}.\${String(el.className).split(' ')[0]} \${JSON.stringify(t.slice(0,30))} fg=\${cs.color} op=\${op.toFixed(2)} size=\${size}\`);
  }
}
return out;

})()`;


/// The focused element, as plain data.
const focused = () =>
    ev(`(() => {
        const a = document.activeElement;
        if (!a || a === document.body) return null;
        const r = a.getBoundingClientRect();
        const cs = getComputedStyle(a);
        return {
            tag: a.tagName.toLowerCase(),
            role: a.getAttribute('role'),
            cls: String(a.className?.baseVal ?? a.className ?? ''),
            name: a.getAttribute('aria-label') || a.textContent.trim(),
            fv: a.matches(':focus-visible'),
            outline: cs.outlineStyle + ' ' + cs.outlineWidth,
            onScreen: r.width > 2 && r.height > 2 && r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight,
        };
    })()`);

try {
    await d.boot(BASE);
    await d.waitFor(`__lit.doc?.name() === 'nina/welcome' && document.querySelectorAll('a.proselink').length > 0`, {
        timeout: 30000,
        label: 'welcome page with its prose links',
    });
    await ev(`document.activeElement?.blur?.(); 1`);

    // ---- the reading view: its bar is the first stop -------------------------
    // A device that never edited opens in the reading view (ReadBar.svelte;
    // the e2e profile keeps editing settings, so switch to it). The bar
    // sits first on screen, so it comes first in the Tab order too.
    // r[verify app.a11y.keyboard]
    await ev(`(async () => { (await __lit.mod('ui')).ui.editChrome = false; })()`);
    await d.waitFor(`!!document.querySelector('nav.readbar')`, { timeout: 5000, label: 'reading bar' });
    {
        await d.key('Tab');
        check('in the reading view, Tab lands in the reading bar first', await ev(`!!document.activeElement?.closest('nav.readbar')`), JSON.stringify(await focused()));
        const unnamed = await ev(`[...document.querySelectorAll('nav.readbar button')].filter((b) => !/\\p{L}{2,}/u.test(b.getAttribute('aria-label') || b.textContent)).length`);
        check('every reading-bar button has a name in words', unnamed === 0, String(unnamed));
        for (const theme of ['light', 'dark']) {
            await ev(`__lit.theme = '${theme}'; 1`);
            await new Promise((r) => setTimeout(r, 400));
            const low = await ev(CONTRAST_PROBE(`nav.readbar`));
            check(`${theme}: the reading bar's text meets WCAG AA`, low.length === 0, low.slice(0, 6).join(' | '));
        }
        await ev(`__lit.theme = 'light'; 1`);
        await ev(`document.querySelector('nav.readbar button[aria-label="Edit"]').focus(); 1`);
        await d.key('Enter');
        check('Enter on ✎ Edit brings the editing chrome', await eventually(async () => !(await ev(`!!document.querySelector('nav.readbar')`)) && !!(await ev(`!!document.querySelector('aside')`))));
        await ev(`document.activeElement?.blur?.(); 1`);
    }

    // ---- Tab walks in; every stop is visible -----------------------------
    // r[verify app.a11y.keys-native]
    // r[verify app.a11y.focus-ring]
    const stops = [];
    let lensTab = null;
    for (let i = 0; i < 80 && !lensTab; i++) {
        await d.key('Tab');
        const f = await focused();
        stops.push(f);
        if (f?.role === 'tab') lensTab = f;
    }
    check('Tab on the bare page moves focus, not the Edit chip', (await ev(`__lit.mode`)) !== 'edit' && !!stops[0], JSON.stringify(stops[0]));
    const blind = stops.filter((f) => f && !(f.onScreen && f.outline === 'solid 2px'));
    check('every Tab stop is on screen with the 2px ring', blind.length === 0, JSON.stringify(blind.slice(0, 4)));
    check('Tab reaches the lens tabs', !!lensTab, `${stops.length} stops, last ${JSON.stringify(stops.at(-1))}`);

    // r[verify app.a11y.focus-once]
    const linkStops = stops.filter((f) => f?.tag === 'a');
    const linkCount = await ev(`document.querySelectorAll('a.proselink').length`);
    check('each prose link is one Tab stop', linkStops.length === linkCount, `${linkStops.length} stops for ${linkCount} links`);
    check('a prose link is named by its text', linkStops.some((f) => f.name === 'play'), JSON.stringify(linkStops.map((f) => f.name)));

    // ---- Enter and SPC press the focused control --------------------------
    // r[verify app.a11y.keyboard]
    const lensNow = async () => (await ev(`(async () => (await __lit.mod('ui')).ui.lens)()`));
    // the ARIA tabs pattern: arrows walk the lens tabs
    const firstTab = (await focused())?.name;
    await d.key('ArrowRight');
    const rightTab = (await focused())?.name;
    await d.key('ArrowLeft');
    check('→ and ← walk the lens tabs', rightTab !== firstTab && (await focused())?.name === firstTab, `${firstTab} → ${rightTab}`);
    await d.key('Tab'); // the second lens tab
    const second = await focused();
    await d.key('Enter');
    const afterEnter = await lensNow();
    check('Enter presses the focused lens tab', afterEnter !== 'everything' && second?.role === 'tab', `${afterEnter} ${JSON.stringify(second)}`);
    check('Enter did not open a card editor', !(await ev(`!!document.activeElement?.closest('.cm-editor')`)));
    await d.key('Tab');
    await d.key(' ');
    const afterSpace = await lensNow();
    check('SPC presses the next lens tab', afterSpace !== afterEnter, `${afterEnter} → ${afterSpace}`);
    check('SPC on a control opens no command menu', !(await ev(`!!document.querySelector('.cmdmenu')`)));
    // back to the whole rail for the name audit
    await ev(`(async () => (await __lit.mod('ui')).ui.lens = 'everything')()`);

    // ---- names and landmarks (the AX tree) --------------------------------
    // r[verify app.a11y.names]
    // r[verify app.a11y.landmarks]
    const { nodes } = await d.send('Accessibility.getFullAXTree');
    const ROLES = new Set(['button', 'link', 'tab', 'menuitem', 'checkbox', 'switch', 'radio', 'option', 'treeitem', 'slider']);
    const unnamed = [];
    let main = false;
    let tools = false;
    for (const n of nodes) {
        if (n.ignored) continue;
        const role = n.role?.value;
        const name = n.name?.value ?? '';
        if (role === 'main') main = true;
        if (role === 'complementary' && name === 'tools') tools = true;
        if (ROLES.has(role) && !/\p{L}{2,}/u.test(name)) unnamed.push(`${role} ${JSON.stringify(name)}`);
    }
    check('every control has a name in words', unnamed.length === 0, unnamed.join(', '));
    check('the page is the main landmark', main);
    check('the rail is a region named tools', tools);

    // r[verify app.a11y.prose-text]
    const twin = await ev(`[...document.querySelectorAll('.liveprose .sronly, .card .sronly')].map((e) => e.textContent).join(' ')`);
    check('prose twins read words, not Typst calls', !/#link\(|#set |#let /.test(twin), twin.slice(0, 200));

    // ---- chrome text contrast, both themes ---------------------------------
    // r[verify app.a11y.contrast]
    // the probe is not blind: a planted grey-on-grey label fails it
    await ev(`(() => { const b = document.createElement('span'); b.id = 'a11y-plant'; b.textContent = 'faint words'; b.style.cssText = 'color:#c8c6c0;font-size:12px'; document.querySelector('aside').appendChild(b); return 1; })()`);
    const planted = await ev(CONTRAST_PROBE(`aside`));
    await ev(`document.getElementById('a11y-plant')?.remove(); 1`);
    check('the contrast probe catches a planted faint label', planted.some((l) => l.includes('faint words')), planted.join(' | '));
    for (const theme of ['light', 'dark']) {
        await ev(`__lit.theme = '${theme}'; 1`);
        await new Promise((r) => setTimeout(r, 600));
        const low = await ev(CONTRAST_PROBE(`aside`));
        check(`${theme}: the rail's text meets WCAG AA`, low.length === 0, low.slice(0, 6).join(' | '));
    }
    await ev(`__lit.theme = 'light'; 1`);

    // ---- the live region ---------------------------------------------------
    // r[verify app.a11y.live]
    await ev(`(async () => { (await __lit.mod('announce')).announce('a11y probe: 3 checks failed', 50); })()`);
    check(
        'the polite live region says the message',
        await eventually(async () => (await ev(`document.querySelector('[role=status][aria-live=polite]')?.textContent`)) === 'a11y probe: 3 checks failed'),
    );

    // ---- a menu holds the focus and gives it back --------------------------
    // r[verify app.a11y.dialogs]
    await ev(`document.querySelector('aside button[aria-label="the menu"]').focus(); 1`);
    await d.key('Enter');
    check('Enter on ☰ opens the command menu with focus in its combobox', await eventually(async () => (await focused())?.role === 'combobox'));
    await d.key('Tab');
    check('Tab stays inside the menu', (await focused())?.role === 'combobox' && (await ev(`!!document.querySelector('.cmdmenu')`)));
    for (const theme of ['light', 'dark']) {
        await ev(`__lit.theme = '${theme}'; 1`);
        await new Promise((r) => setTimeout(r, 400));
        const low = await ev(CONTRAST_PROBE(`.cmdmenu`));
        check(`${theme}: the command menu's text meets WCAG AA`, low.length === 0, low.slice(0, 6).join(' | '));
    }
    await ev(`__lit.theme = 'light'; 1`);
    await d.key('ArrowDown');
    const active = await ev(`(() => { const i = document.querySelector('.cmdq'); const id = i.getAttribute('aria-activedescendant'); return id && document.getElementById(id)?.getAttribute('aria-selected'); })()`);
    check('the active option follows the arrows', active === 'true', String(active));
    await d.key('Escape');
    check('Esc gives focus back to ☰', await eventually(async () => (await focused())?.name === 'the menu'), JSON.stringify(await focused()));

    // ---- a button card answers Enter ---------------------------------------
    // r[verify app.a11y.kind-face]
    await d.openPage('hypercard');
    await d.waitFor(`document.querySelectorAll('.kindface[role=button]').length >= 3`, { timeout: 15000, label: 'hypercard faces' });
    const at = () => ev(`__lit.cards.find((c) => c.props?.name === 'records')?.props?.at ?? null`);
    const before = await at();
    // the faces re-render while the page settles: focus until it holds
    const focusNext = `(() => { const f = [...document.querySelectorAll('.kindface')].find((f) => f.getAttribute('aria-label')?.startsWith('next')); f?.focus(); return document.activeElement === f && !!f; })()`;
    check('the next ▶ button card takes focus', await eventually(() => ev(focusNext), { timeout: 10000, interval: 300 }));
    await d.key('Enter');
    check('Enter on the next ▶ button card sends its click', await eventually(async () => (await at()) !== before, { timeout: 15000 }), `${before} → ${await at()}`);
    const field = await ev(`[...document.querySelectorAll('.kindface')].map((f) => f.getAttribute('aria-label')).find((l) => l.endsWith(', field'))`);
    check('a field reads its name and value', /^\w+: .+, field$/.test(field ?? ''), String(field));

    // ---- an interactive picture's region answers Enter -----------------------
    // r[verify app.a11y.picture]
    await ev(`__lit.agentOp('goto', { page: 'zz-a11y-pad', create: true })`);
    await d.waitFor(`__lit.doc?.name() === 'zz-a11y-pad'`, { timeout: 20000, label: 'pad page' });
    await ev(`(() => { const doc = __lit.doc; for (const c of doc.cards()) doc.deleteCard(c.id); doc.addCard(48, 48, 640, 'code', ${JSON.stringify(PAD)}); doc.dirty(); __lit.syncCards(); __lit.kick(); return 1; })()`);
    await d.waitFor(`!!document.querySelector('.vizpoke[aria-label="pad"]')`, { timeout: 60000, label: 'pad region' });
    const group = await ev(`document.querySelector('.vizpoke[aria-label="pad"]').closest('[role=group]')?.getAttribute('aria-label')`);
    check('the picture is a group named for its let', group === 'pad, a picture', String(group));
    const padLine = `(__lit.cards.find((c) => c.text.includes('let pad =')) ?? { text: '' }).text.match(/let pad = [^\\n]*/)?.[0] ?? ''`;
    const focusPad = `(() => { const r = document.querySelector('.vizpoke[aria-label="pad"]'); r?.focus(); return !!r && document.activeElement === r; })()`;
    check('the pad region takes keyboard focus', await eventually(() => ev(focusPad), { timeout: 10000, interval: 300 }));
    await d.key('Enter');
    check('Enter on the region is a press its respond hears', await eventually(async () => /taps\s*[:=]\s*1\b/.test(await ev(padLine)), { timeout: 30000 }), await ev(padLine));
    await d.key('Tab');
    check('Tab leaves the pressed picture', (await ev(`__lit.vizFocus ?? null`)) === null);

    // ---- the keyboard zooms the sheet ---------------------------------------
    // r[verify app.a11y.zoom]
    await ev(`document.activeElement?.blur?.(); 1`);
    const z0 = await ev(`__lit.zoom`);
    await d.key('=');
    const z1 = await ev(`__lit.zoom`);
    await d.key('-');
    const z2 = await ev(`__lit.zoom`);
    check('= grows the page, - shrinks it back', z1 > z0 * 1.2 && Math.abs(z2 - z0) < 1e-6, `${z0} → ${z1} → ${z2}`);

    // ---- after a pointer press -------------------------------------------
    await ev(`document.activeElement?.blur?.(); window.dispatchEvent(new PointerEvent('pointerdown', { pointerType: 'mouse' })); 1`);
    await d.key('Tab', { modifiers: SHIFT });
    check('Shift+Tab on the bare page moves focus', !!(await focused()) && (await ev(`__lit.mode`)) !== 'edit');
    await ev(`document.activeElement?.blur?.(); 1`);
    await d.key('Tab');
    check('after a pointer press, Tab is the Edit shortcut', await eventually(async () => (await ev(`__lit.mode`)) === 'edit'));
    await d.key('Escape');

    // ---- the landing quiz keeps its keys -----------------------------------
    // r[verify app.a11y.dialogs]
    await ev(`dispatchEvent(new Event('nina:landing')); 1`);
    await d.waitFor(`!!document.querySelector('.landing h1')`, { timeout: 5000, label: 'landing quiz' });
    await eventually(() => ev(`document.activeElement?.tagName === 'H1'`));
    const modeBefore = await ev(`__lit.mode`);
    await d.key('Tab');
    check('Tab from the quiz heading stays in the quiz and leaves Edit alone', (await ev(`!!document.activeElement?.closest('.landing')`)) && (await ev(`__lit.mode`)) === modeBefore, JSON.stringify(await focused()));
    await d.key('Tab', { modifiers: SHIFT });
    check('Shift+Tab from the first answer wraps inside the quiz', await ev(`!!document.activeElement?.closest('.landing')`), JSON.stringify(await focused()));
    await ev(`document.querySelector('.landing a.skip')?.click(); 1`);
    check('the quiz closes', await eventually(async () => !(await ev(`!!document.querySelector('.landing')`))));
} catch (e) {
    console.log(`  FAIL ${e.message}`);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'a11y: all ok' : 'a11y: FAILED');
process.exit(ok ? 0 : 1);
