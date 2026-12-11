// Shared kit for the `flows_*.js` suites: boot the app at a viewport,
// inject an in-page probe (`window.__flows`), and report checks the way
// the other e2e scripts do (`ok …` / `FAIL …` lines, exit 1 on a FAIL).
//
// This file is a helper, not a suite. Run directly it prints SKIP and
// exits 2, which e2e/run.js counts as a skip.
//
// The probe answers the questions a naive-user clickthrough asks after
// every press:
//   controls(scope)  visible interactive controls, with their labels and boxes
//   sig()            a signature of observable app state (DOM shape, aria
//                    state, focus, input values, page/desk/mode/tool)
//   clipped()        open popovers, menus and dialogs that leave the viewport
//   occluded(scope)  visible controls whose center a press would not reach
//   overlaps(scope)  pairs of visible chrome controls whose boxes intersect
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { fileURLToPath } from 'node:url';
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const DESKTOP = { name: 'desktop', width: 1440, height: 900, deviceScaleFactor: 1, mobile: false };
export const MOBILE = { name: 'mobile', width: 390, height: 844, deviceScaleFactor: 2, mobile: true };
export const DESK_IDS = ['document', 'studio', 'ide', 'lounge'];

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// The in-page probe. Kept as a string so it can be installed with
/// `Page.addScriptToEvaluateOnNewDocument` and survive reloads.
export const PROBE = String.raw`(() => {
  if (window.__flows) return;
  const SEL = 'button, [role=button], [role=radio], [role=menuitem], [role=menuitemradio], [role=menuitemcheckbox], [role=tab], [role=option], [role=switch], a[href], input, select, textarea, summary';
  const POP = '[role=menu], [role=dialog], [role=listbox], [role=tooltip], [aria-modal=true], dialog[open], .popover, [class*="-pop"]:not([class*="-pop-"]), [class*="menu"][class*="pop"]';
  const hiddenByAncestor = (el) => {
    for (let p = el; p && p !== document.documentElement; p = p.parentElement) {
      if (p.classList?.contains('sronly') || p.classList?.contains('sr-only')) return true;
      if (p.getAttribute?.('aria-hidden') === 'true' && p !== el) return true;
      const cs = getComputedStyle(p);
      if (cs.display === 'none' || cs.visibility === 'hidden' || +cs.opacity === 0) return true;
      if (cs.clipPath && cs.clipPath.startsWith('inset(50%')) return true;
      if (cs.clip && cs.clip.startsWith('rect(0px') ) return true;
    }
    return false;
  };
  const box = (el) => { const r = el.getBoundingClientRect(); return { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height), r: Math.round(r.right), b: Math.round(r.bottom) }; };
  const vis = (el) => {
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return false;
    if (r.right <= 0 || r.bottom <= 0 || r.left >= innerWidth || r.top >= innerHeight) return false;
    return !hiddenByAncestor(el);
  };
  const name = (n) => n ? n.tagName.toLowerCase() + (n.id ? '#' + n.id : '') + [...(n.classList || [])].slice(0, 3).map((c) => '.' + c).join('') : 'nothing';
  const label = (el) => (el.getAttribute('aria-label') || el.getAttribute('data-testid') || el.getAttribute('title') || (el.textContent || '').trim() || el.getAttribute('placeholder') || el.getAttribute('name') || el.tagName).replace(/\s+/g, ' ').trim().slice(0, 60);
  const inContent = (el) => !!el.closest('.card, .cm-editor, .cards, .prosecol, [data-card-id], .pagebody');
  const path = (el) => { const out = []; for (let p = el; p && p !== document.body && out.length < 6; p = p.parentElement) { let s = p.tagName.toLowerCase(); const c = [...(p.classList || [])].filter((x) => !x.startsWith('svelte-')).slice(0, 2).join('.'); if (c) s += '.' + c; const t = p.getAttribute && p.getAttribute('data-testid'); if (t) s += '[data-testid=' + t + ']'; const al = p.getAttribute && p.getAttribute('aria-label'); if (al && p === el) s += '[aria-label="' + al.replace(/"/g, '') + '"]'; out.unshift(s); } return out.join(' > '); };
  const controls = (scope = 'chrome') => {
    const out = [];
    let i = 0;
    for (const el of document.querySelectorAll(SEL)) {
      if (!vis(el)) continue;
      if (scope === 'chrome' && inContent(el)) continue;
      if (el.disabled || el.getAttribute('aria-disabled') === 'true') continue;
      if (getComputedStyle(el).pointerEvents === 'none') continue;
      // nested interactive (a button inside a button-like row) counts once, by the outer
      const outer = el.parentElement && el.parentElement.closest(SEL);
      if (outer && vis(outer) && !inContent(outer) && outer.tagName !== 'A') continue;
      el.dataset.flowsId = String(i);
      out.push({ id: i++, label: label(el), tag: el.tagName.toLowerCase(), type: el.type || '', role: el.getAttribute('role') || '', checked: el.getAttribute('aria-checked'), expanded: el.getAttribute('aria-expanded'), path: path(el), box: box(el) });
    }
    return out;
  };
  const hash = (s) => { let h = 2166136261 >>> 0; for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 16777619) >>> 0; } return h.toString(36); };
  const sigParts = () => {
    const L = window.__lit;
    const parts = [];
    const safe = (f) => { try { return f(); } catch { return '?'; } };
    parts.push('url:' + location.pathname + location.hash);
    parts.push('page:' + safe(() => L.doc.name()));
    parts.push('desk:' + safe(() => L.deskUi.get()));
    parts.push('mode:' + safe(() => L.mode) + '/' + safe(() => L.tool));
    parts.push('view:' + safe(() => [Math.round(L.zoom * 1000), JSON.stringify(L.pan)].join(',')));
    parts.push('cards:' + safe(() => L.cards.length + ':' + L.cards.map((c) => c.kind + (c.text || '').length).join(',')));
    parts.push('focus:' + name(document.activeElement));
    parts.push('html:' + document.documentElement.className + JSON.stringify({ ...document.documentElement.dataset }));
    parts.push('fs:' + !!document.fullscreenElement);
    let shape = 0;
    for (const el of document.body.querySelectorAll('*')) {
      if (el.closest('svg') && el.tagName !== 'svg') continue;
      shape++;
      const a = [el.getAttribute('aria-expanded'), el.getAttribute('aria-checked'), el.getAttribute('aria-pressed'), el.getAttribute('aria-selected'), el.hasAttribute('open') ? 'open' : '', el.getAttribute('data-state')].filter((x) => x != null && x !== '').join('|');
      if (a) parts.push(name(el) + '=' + a);
    }
    for (const el of document.querySelectorAll('input, textarea, select')) parts.push('v:' + name(el) + '=' + (el.type === 'checkbox' || el.type === 'radio' ? el.checked : String(el.value).slice(0, 80)));
    for (const el of document.querySelectorAll('button')) if (vis(el) && !inContent(el)) parts.push('b:' + (el.textContent || '').trim().slice(0, 30) + (el.classList.contains('active') || el.classList.contains('on') ? '*' : ''));
    parts.push('shape:' + shape);
    parts.push('pops:' + [...document.querySelectorAll(POP)].filter(vis).length);
    return parts;
  };
  const sig = () => hash(sigParts().join('\n'));
  const pops = () => [...document.querySelectorAll(POP)].filter(vis);
  const clipped = (tol = 1) => {
    const out = [];
    for (const el of pops()) {
      const b = box(el);
      // a full-screen sheet is allowed to be exactly the viewport
      if (b.x < -tol || b.y < -tol || b.r > innerWidth + tol || b.b > innerHeight + tol) out.push({ el: path(el), label: label(el), box: b, vw: innerWidth, vh: innerHeight });
    }
    return out;
  };
  const occluded = (scope = 'chrome') => {
    const out = [];
    for (const c of controls(scope)) {
      const el = document.querySelector('[data-flows-id="' + c.id + '"]');
      const r = el.getBoundingClientRect();
      // clamp the probe point into the viewport: a control half off-screen is clipped(), not occluded
      const x = Math.min(innerWidth - 1, Math.max(0, r.left + r.width / 2));
      const y = Math.min(innerHeight - 1, Math.max(0, r.top + r.height / 2));
      const top = document.elementFromPoint(x, y);
      if (!top || !(top === el || el.contains(top))) out.push({ label: c.label, path: c.path, by: top ? path(top) : 'nothing', box: c.box });
    }
    return out;
  };
  const el = (id) => document.querySelector('[data-flows-id="' + id + '"]');
  const overlaps = (scope = 'chrome', min = 4) => {
    const cs = controls(scope);
    const out = [];
    for (let i = 0; i < cs.length; i++) for (let j = i + 1; j < cs.length; j++) {
      const a = cs[i].box, b = cs[j].box;
      const w = Math.min(a.r, b.r) - Math.max(a.x, b.x), h = Math.min(a.b, b.b) - Math.max(a.y, b.y);
      if (w > min && h > min) {
        const ea = document.querySelector('[data-flows-id="' + cs[i].id + '"]'), eb = document.querySelector('[data-flows-id="' + cs[j].id + '"]');
        if (ea.contains(eb) || eb.contains(ea)) continue;
        out.push({ a: cs[i].label, b: cs[j].label, ap: cs[i].path, bp: cs[j].path, w, h });
      }
    }
    return out;
  };
  // A control in a sideways scroller (the phone format bar) is reachable by
  // scrolling, so it does not count as cut off.
  const inScroller = (el) => { for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) { const ox = getComputedStyle(p).overflowX; if ((ox === 'auto' || ox === 'scroll') && p.scrollWidth > p.clientWidth + 1) return true; } return false; };
  const offscreen = (scope = 'chrome') => controls(scope).filter((c) => (c.box.x < -1 || c.box.r > innerWidth + 1) && !inScroller(el(c.id))).map((c) => ({ label: c.label, path: c.path, box: c.box }));
  // Cards that the canvas cuts at its left or right edge: content a person cannot see.
  const cutCards = () => {
    const wrap = document.querySelector('.canvas-wrap');
    if (!wrap) return [];
    const w = wrap.getBoundingClientRect();
    const out = [];
    for (const el of document.querySelectorAll('.card[data-card-id]')) {
      if (!vis(el)) continue;
      const r = el.getBoundingClientRect();
      if (r.bottom < w.top || r.top > w.bottom) continue;
      if ((r.left < w.left - 1 && r.right > w.left) || (r.right > w.right + 1 && r.left < w.right)) out.push({ card: el.dataset.cardId.slice(0, 8), kind: [...el.classList].filter((c) => !c.startsWith('svelte-') && c !== 'card').join('.'), box: box(el), canvas: { x: Math.round(w.left), r: Math.round(w.right) } });
    }
    return out;
  };
  const pageOverflowX = () => Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) - innerWidth;
  window.__flows = { controls, sig, sigParts, clipped, occluded, overlaps, offscreen, pops: () => pops().map((p) => ({ path: path(p), label: label(p), box: box(p) })), el, label, path, vis, pageOverflowX, cutCards };
})();`;

/// One reporter per suite: `ok(name, cond, detail)` prints and records.
export function reporter(suite) {
    const results = [];
    const t0 = Date.now();
    let section = '';
    return {
        results,
        section(s) {
            section = s;
            console.log(`\n== ${s}`);
        },
        ok(name, cond, detail = '') {
            const line = `${cond ? 'ok' : 'FAIL'} ${section ? `[${section}] ` : ''}${name}${cond ? '' : ` — ${typeof detail === 'string' ? detail : JSON.stringify(detail)}`}`;
            results.push({ name, section, ok: !!cond, line });
            console.log(`  ${line}`);
            return !!cond;
        },
        info(m) {
            console.log(`  · ${m}`);
        },
        lap(m) {
            console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
        },
        get failed() {
            return results.filter((r) => !r.ok);
        },
        finish() {
            const f = results.filter((r) => !r.ok);
            console.log(`\n${suite}: ${results.length - f.length}/${results.length} ok in ${((Date.now() - t0) / 1000).toFixed(1)}s`);
            for (const r of f) console.log(`FAIL ${r.section ? `[${r.section}] ` : ''}${r.name}`);
            if (!f.length) console.log('all green');
            return f.length ? 1 : 0;
        },
    };
}

/// Errors that are environment noise in a headless run, not app bugs:
/// dev side services this suite does not start (diff server, agent
/// bridge), and a favicon fetch.
export const NOISE = [
    /net::ERR_CONNECTION_REFUSED http:\/\/127\.0\.0\.1:\d+\/health/,
    /__diff\/health/,
    /favicon/,
    /ERR_INTERNET_DISCONNECTED/,
    /status of 50[24] \(Bad Gateway|Gateway Timeout\)/,
    /library\.json/,
    /ERR_NAME_NOT_RESOLVED/,
    /relay\..*ERR_/,
    /wss?:\/\/.*failed/i,
];
export const realErrors = (list) => list.filter((e) => !NOISE.some((re) => re.test(e)));

/// Apply a viewport to a running driver.
export async function setViewport(d, vp) {
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: vp.width,
        height: vp.height,
        deviceScaleFactor: vp.deviceScaleFactor ?? 1,
        mobile: !!vp.mobile,
    });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: !!vp.mobile, maxTouchPoints: vp.mobile ? 5 : 0 }).catch(() => {});
}

/// Boot one Chrome on the app at `vp`, light colour scheme, probe installed.
/// `args` are extra Chrome flags (e.g. `--disable-features=WebGPU`).
export async function startApp({ vp = DESKTOP, light = true, args = [], nomint = true, shell = false, page = null, reader = false, hash = '', bundle = null } = {}) {
    const vite = await serve();
    const d = await Driver.launch({ shell, args, reader });
    try {
        await setViewport(d, vp);
        if (light)
            await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] }).catch(() => {});
        await d.send('Page.addScriptToEvaluateOnNewDocument', { source: PROBE });
        // The theme preference defaults to "system", so the emulated
        // scheme decides it; a suite that wants dark passes `light: false`.
        await d.boot(vite.base + hash, bundle ? { bundle, timeout: 120000 } : { nomint, timeout: 120000 });
        await d.eval(PROBE);
        if (page) await d.openPage(page, { timeout: 30000 });
    } catch (e) {
        await d.close().catch(() => {});
        await vite.close();
        throw e;
    }
    return {
        d,
        base: vite.base,
        async close() {
            await d.close().catch(() => {});
            await vite.close();
        },
    };
}

/// Evaluate with awaitPromise; a short alias every suite uses.
export const ev = (d, expr) => d.eval(expr, true);

/// Make (or reopen) a scratch page with a prose card and a code card, so
/// every desk has something to show. Returns { prose, code } card ids.
export async function scratchPage(d, name = 'zz-flows') {
    await d.openPage(name, { timeout: 30000 });
    return ev(
        d,
        `(() => {
        const doc = __lit.doc;
        let prose = __lit.cards.find((c) => c.kind === 'prose');
        let code = __lit.cards.find((c) => c.kind === 'code');
        if (!prose) { doc.addCard(60, 60, 560, 'prose', '= Flows scratch\\n\\nA paragraph a person would write.'); }
        if (!code) { doc.addCard(60, 360, 560, 'code', 'let n = 41 + 1\\ncheck n == 42\\n'); }
        doc.dirty(); __lit.syncCards(); __lit.kick?.();
        prose = __lit.cards.find((c) => c.kind === 'prose'); code = __lit.cards.find((c) => c.kind === 'code');
        return { prose: prose?.id, code: code?.id };
    })()`,
    );
}

/// Switch desk the way a person does: the desktop segmented control, or
/// the phone's compact desk menu.
export async function clickDesk(d, id) {
    const desktopTab = await ev(d, `(() => { const b = document.querySelector('[data-desk-tab="${id}"]'); return !!b && __flows.vis(b); })()`);
    if (desktopTab) {
        await d.clickQuery(`document.querySelector('[data-desk-tab="${id}"]')`);
    } else {
        const open = await ev(d, `!!document.querySelector('.db-desk-pop')`);
        if (!open) await d.clickQuery(`document.querySelector('[data-testid=mobile-desk-trigger]')`);
        await d.waitFor(`!!document.querySelector('.db-desk-pop')`, { timeout: 5000, label: 'desk menu open' });
        await d.clickQuery(`[...document.querySelectorAll('.db-desk-pop [role=menuitemradio]')].find((b) => b.textContent.trim().toLowerCase().startsWith(${JSON.stringify(id === 'ide' ? 'ide' : id)}))`);
    }
    await d.waitFor(`__lit.deskUi.get() === ${JSON.stringify(id)}`, { timeout: 5000, label: `desk ${id}` });
    await d.frames(2);
}

/// Read or Edit through the header's segmented pill.
export async function clickMode(d, mode) {
    const want = mode === 'read';
    const now = await ev(d, `!!__lit.readMode || document.querySelector('.db-mode-seg [data-mode=read]')?.getAttribute('aria-checked') === 'true'`);
    if (now === want) return;
    await d.clickQuery(`document.querySelector('.db-mode-seg [data-mode=${mode}]')`);
    await d.waitFor(`document.querySelector('.db-mode-seg [data-mode=${mode}]')?.getAttribute('aria-checked') === 'true'`, { timeout: 5000, label: `mode ${mode}` });
    await d.frames(2);
}

/// Save a screenshot for a failure report; returns the path.
export async function shot(d, name) {
    const dir = join(tmpdir(), 'lit-flows-shots');
    mkdirSync(dir, { recursive: true });
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    const p = join(dir, `${name.replace(/[^a-z0-9_-]+/gi, '_')}.png`);
    writeFileSync(p, Buffer.from(s.data, 'base64'));
    return p;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
    console.log('SKIP flows_lib.js is the shared kit for the flows_*.js suites, not a suite');
    process.exit(2);
}
