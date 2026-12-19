// The phone measurement probe: what a phone reader's column looks like,
// read from the DOM of an open page under iPhone emulation (390x844,
// touch). `tools/phone-audit.lina` and `corpus_invariants_try.lina` both
// evaluate it, so the audit and the corpus sweep measure the same way.
// It returns a JSON string:
//
//   flow         the page reads as a phone column (src/phoneflow.ts)
//   overflow     CSS px of content wider than the screen; overflowSample
//                names the cards and the widest element in each
//   proseBodyPx  the smallest on-screen size of Typst prose body text
//   smallText    visible HTML text under 12 CSS px, after zoom
//   tinyText     the same under 9 CSS px (the corpus sweep's floor)
//   targets      tappable controls under 24x24 CSS px (WCAG 2.5.8)
//   tight        tappable controls under 44x44 (Apple HIG, advisory)
//   keyOnly, faces, mounted, navrefusal, armed: see phone-audit.lina
export const PHONE_PROBE = `(() => {
    const W = innerWidth;
    const vis = (e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e);
        return r.width > 0 && r.height > 0 && cs.visibility !== 'hidden' && cs.display !== 'none' && r.bottom > 0 && r.top < innerHeight * 6; };
    const zoomOf = (e) => { let z = 1; for (let n = e; n && n.nodeType === 1; n = n.parentElement) z *= parseFloat(getComputedStyle(n).zoom) || 1; return z; };
    const label = (e) => (e.getAttribute('aria-label') || e.title || e.innerText || e.value || e.tagName).trim().slice(0, 40);
    // Where a sample sits: the card's kind and the element's own class
    // path up to the card, so a triage can group samples by component.
    const kinds = new Map((window.__lit?.cards ?? []).map((c) => [c.id, c.kind]));
    const where = (e) => {
        const card = e.closest('[data-card-id]');
        const parts = [];
        for (let n = e; n && n !== card && parts.length < 4; n = n.parentElement) {
            const c = String(n.className?.baseVal ?? n.className ?? '').trim().split(/\\s+/).filter((x) => x && !x.startsWith('svelte-'))[0];
            parts.unshift(n.tagName.toLowerCase() + (c ? '.' + c : ''));
        }
        return { card: card?.getAttribute('data-card-id') ?? null, kind: kinds.get(card?.getAttribute('data-card-id')) ?? null, path: parts.join('>') };
    };
    const flow = !!document.querySelector('.cards.phoneflow');
    const col = document.querySelector('.cards');
    // scrollWidth rounds subpixel wobble up to a whole px (a
    // card 0.6px over the content box reports "1"). Under 2px
    // of scroll is a rounding artifact, not a reflow failure.
    const overflow = flow ? Math.max(0, col.scrollWidth - col.clientWidth - 1)
        : Math.max(0, ...[...document.querySelectorAll('.card')].filter(vis).map((e) => e.getBoundingClientRect().right - W));
    // What overflows: each card wider than the screen, or holding an
    // element that reaches past it, with that element's tag and class.
    const wide = [];
    if (overflow > 0)
        for (const c of document.querySelectorAll('.cards > .card')) {
            if (!vis(c)) continue;
            const cr = c.getBoundingClientRect();
            let worst = null;
            let n = 0;
            for (const e of c.querySelectorAll('*')) {
                if (++n > 3000) break;
                const q = e.getBoundingClientRect();
                if (q.width > 0 && q.right > W + 1 && (!worst || q.right > worst.r))
                    worst = { r: q.right, el: e.tagName.toLowerCase() + '.' + String(e.className?.baseVal ?? e.className ?? '').trim().split(/\\s+/).slice(0, 2).join('.') };
            }
            if (cr.right > W + 1 || worst) wide.push({ card: c.getAttribute('data-card-id'), kind: kinds.get(c.getAttribute('data-card-id')) ?? null, right: Math.round(Math.max(cr.right, worst?.r ?? 0)), el: worst?.el ?? null });
        }
    const small = [];
    const tiny = [];
    for (const e of document.querySelectorAll('.cards p, .cards span, .cards div, .cards td, .cards label, .cards button')) {
        if (!vis(e) || e.closest('.sronly, [aria-hidden=true]') || ![...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue;
        const px = parseFloat(getComputedStyle(e).fontSize) * zoomOf(e);
        if (px < 12) small.push({ px: Math.round(px * 10) / 10, text: e.textContent.trim().slice(0, 30) });
        if (px < 9) tiny.push({ px: Math.round(px * 10) / 10, text: e.textContent.trim().slice(0, 30), ...where(e) });
    }
    // Typst prose draws its words as SVG, which the HTML scan
    // above cannot see. Body text is 13 pt = 13 page units, so
    // its on-screen size is 13 x the CSS px per unit at the card.
    const proseBody = [...document.querySelectorAll('.card.prose')].filter(vis).map((e) => {
        const img = e.querySelector('.proseimg');
        const unitPx = img ? img.getBoundingClientRect().width / (parseFloat(img.style.width) || 1) : zoomOf(e);
        return Math.round(13 * unitPx * 10) / 10;
    });
    // .sronly / aria-hidden controls exist for assistive tech
    // only — clipped to 1px, they are not touch targets.
    const taps = [...document.querySelectorAll('button, a[href], input:not([type=hidden]), select, textarea, [role=button], [onclick]')]
        .filter((e) => vis(e) && !e.closest('.sronly, [aria-hidden=true]'));
    const size = (e) => { const r = e.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; };
    const targets = taps.filter((e) => { const [w, h] = size(e); return w < 24 || h < 24; }).map((e) => ({ el: label(e), size: size(e), ...where(e) }));
    const tight = taps.filter((e) => { const [w, h] = size(e); return (w < 44 || h < 44) && w >= 24 && h >= 24; }).length;
    const text = document.querySelector('.cards')?.innerText ?? '';
    const cues = [...new Set((text.match(/\\b(arrow keys?|WASD|press (the )?[A-Z]\\b|space ?bar|press space|shift\\+|ctrl\\+|⌘)/gi) ?? []).map((s) => s.toLowerCase()))];
    const names = taps.map((e) => label(e).toLowerCase()).join(' ');
    const keyOnly = cues.filter((c) => !names.includes(c.replace(/^press (the )?/, '')));
    const faces = [...document.querySelectorAll('.cardpin, .vizpin')].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; }).length;
    // What actually mounted (the doc's own name, not the link's)
    // and whether the named refusal is up. A dead link that
    // landed on 'welcome' with neither is the silent welcome.
    const mounted = window.__lit?.doc?.name?.() ?? null;
    const navrefusal = !!document.querySelector('[data-navrefusal]');
    const armed = !!window.__lit?.nav?.armed;
    return JSON.stringify({ flow, overflow: Math.round(overflow), overflowSample: wide.slice(0, 4), proseBodyPx: proseBody.length ? Math.min(...proseBody) : null, smallText: small.length, smallSample: small.slice(0, 5), tinyText: tiny.length, tinySample: tiny.slice(0, 5),
        targets: targets.length, targetSample: targets.slice(0, 8), tight, keyOnly, faces, mounted, navrefusal, armed });
})()`;

/// The page title against the fixed chrome at the top of the phone
/// column: the status chip and the sheet toggle. Screen rects; a pair
/// that overlaps in both axes is a violation.
export const CHROME_PROBE = `(() => {
    const vis = (e) => { if (!e) return null; const cs = getComputedStyle(e); if (cs.display === 'none' || cs.visibility === 'hidden') return null; const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 ? r : null; };
    const title = vis(document.querySelector('.cards.phoneflow > .pagetitle .pt'));
    if (!title) return { hits: [] };
    const hits = [];
    for (const [name, sel] of [['status', '.status'], ['toggle', '.flowtoggle']]) {
        const r = vis(document.querySelector(sel));
        if (!r) continue;
        const ow = Math.min(r.right, title.right) - Math.max(r.left, title.left);
        const oh = Math.min(r.bottom, title.bottom) - Math.max(r.top, title.top);
        if (ow > 0 && oh > 0) hits.push({ with: name, ow: Math.round(ow), oh: Math.round(oh) });
    }
    return { hits };
})()`;
