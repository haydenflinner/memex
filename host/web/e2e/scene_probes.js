// The fixed vocabulary of a scene (e2e/scenes/e2e-kit.lina), as the
// runner implements it: how an element is found, what each probe
// reads, and when a value passes. One entry per variant of the kit's
// `El`, `Probe` and `Is`. A scene names these; it holds no JavaScript.
const js = JSON.stringify;
const N = '__lit.network()';

/** A text a step takes: written in the scene, or kept by an earlier step. */
export function argOf(a, kept) {
    if (a.variant === 'Lit') return a.text;
    if (a.variant === 'Join') return a.parts.map((p) => argOf(p, kept)).join('');
    if (!(a.name in kept)) throw new Error(`no step remembered "${a.name}"`);
    return kept[a.name];
}

const HOW = {
    Equals: (t) => `e.textContent.trim() === ${js(t)}`,
    Starts: (t) => `e.textContent.trim().startsWith(${js(t)})`,
    Includes: (t) => `e.textContent.includes(${js(t)})`,
};

/** The page expression that resolves to an `El`'s element. */
export function elJs(el) {
    if (el.variant === 'Css') return `document.querySelector(${js(el.sel)})`;
    if (el.variant === 'Said') return `[...document.querySelectorAll(${js(el.sel)})].find((e) => ${HOW[el.how.variant](el.text)})`;
    if (el.variant === 'In') return `(${elJs(el.outer)})?.querySelector(${js(el.sel)})`;
    if (el.variant === 'Up') return `(${elJs(el.from)})?.closest(${js(el.sel)})`;
    throw new Error(`no element kind ${el.variant}`);
}

// A link's ticket rides in its URL as base64url JSON after `t=link.`.
const TICKET = /([#&]t=link\.)([^&#\s]+)/;
const ticketOf = (url) => JSON.parse(Buffer.from(TICKET.exec(url)[2], 'base64url').toString('utf8'));
const withTicket = (url, t) => url.replace(TICKET, (_m, head) => head + Buffer.from(JSON.stringify(t)).toString('base64url'));

/// An element's rounded box, through `pick`, or null when it is absent.
const boxJs = (el, pick) => `(() => { const e = ${elJs(el)}; if (!e) return null; const r = e.getBoundingClientRect(), R = Math.round; return ${pick}; })()`;
// What a thumb presses: the controls below that are laid out.
const THUMBS = ['button', 'select', 'input:not([type=checkbox])', 'summary'];

/// Probes that read the actor's page. Each answers a page expression.
const PAGE = {
    Exists: (p) => `!!(${elJs(p.el)})`,
    Text: (p) => `(${elJs(p.el)})?.textContent.trim() ?? null`,
    Seen: (p) => `(${elJs(p.el)})?.innerText ?? null`,
    Texts: (p) => `[...document.querySelectorAll(${js(p.sel)})].map((e) => e.textContent.trim())`,
    Value: (p) => `(${elJs(p.el)})?.value ?? null`,
    Box: (p) => boxJs(p.el, `{ l: R(r.left), t: R(r.top), r: R(r.right), b: R(r.bottom), w: R(r.width), h: R(r.height) }`),
    Gaps: (p) => boxJs(p.el, `{ left: R(r.left), top: R(r.top), right: innerWidth - R(r.right), bottom: innerHeight - R(r.bottom) }`),
    SmallTargets: (p) =>
        `[...document.querySelectorAll(${js(THUMBS.map((t) => `${p.sel} ${t}`).join(', '))})].filter((e) => e.offsetParent !== null)` +
        `.map((e) => { const r = e.getBoundingClientRect(); return { t: (e.getAttribute('aria-label') || e.textContent || e.placeholder || e.tagName).trim().slice(0, 30), w: Math.round(r.width), h: Math.round(r.height) }; })` +
        `.filter((c) => c.w < ${p.min} || c.h < ${p.min})`,
    ScrollsSideways: (p) => `(() => { const e = ${elJs(p.el)}; return e.scrollWidth > e.clientWidth + 1 || document.documentElement.scrollWidth > innerWidth + 1; })()`,
    Connected: () => `!!${N}.connected`,
    Person: () => `${N}.person`,
    PageId: () => `__lit.doc?.id ?? null`,
    PageName: () => `__lit.doc?.name() ?? null`,
    PageRoster: () => `(__lit.doc && ${N}.rosterOf(__lit.doc.id)) || null`,
    Status: () => `__lit.status`,
    HasPage: (p) => `__lit.pages.some((p) => p.name === ${js(p.name)})`,
    HasCard: (p) => `__lit.cards.some((c) => !!c.text && c.text.includes(${js(p.text)}))`,
    Ring: () => `${N}.audience()?.ring ?? null`,
    PageListed: () => `!!${N}.listed()`,
    Arrivals: () => `${N}.arrivals()`,
    Arrival: (p, k) => `${N}.arrivals().find((a) => a.page === ${js(argOf(p.roster, k))}) ?? null`,
    // A received page's local id is `library-<host>-<roster>`.
    Filed: (p, k) => `__lit.pages.find((p) => p.id.startsWith('library-') && p.id.endsWith(${js(argOf(p.roster, k))}))?.id ?? null`,
    OtherPage: (p, k) => `__lit.pages.find((p) => p.id !== ${js(argOf(p.than, k))})?.id ?? ''`,
    PageMeta: (p, k) => `__lit.doc.page.metaGet(${js(argOf(p.key, k))}) ?? null`,
    View: (p, k) => `${N}.view(${js(argOf(p.roster, k))}) ?? null`,
    // A live link sits among a roster's members too, so people are the `p:` ones.
    People: (p, k) => `(${N}.view(${js(argOf(p.roster, k))})?.members ?? []).filter((m) => m.principal.startsWith('p:'))`,
    Role: (p, k) => `${N}.role(${js(argOf(p.roster, k))})`,
    RoleOf: (p, k) => `${N}.view(${js(argOf(p.roster, k))})?.members.find((m) => m.principal === ${js('p:' + argOf(p.person, k))})?.role ?? null`,
    LiveLink: (p, k) => `${N}.view(${js(argOf(p.roster, k))})?.links.find((l) => l.live)?.id ?? null`,
    Guest: () => `${N}.guest() ?? null`,
    Js: (p) => p.expr,
};

/// Probes that need no browser.
const HERE = {
    Kept: (p, k) => argOf({ variant: 'Kept', name: p.name }, k),
    Ticket: (p, k) => ticketOf(argOf(p.url, k)),
    LinkWithout: (p, k) => {
        const url = argOf(p.url, k);
        const { [p.field]: _cut, ...rest } = ticketOf(url);
        return withTicket(url, rest);
    },
};

/** How to read a probe: `{ expr, post }`, a page expression and what
 *  to do with its value, or `{ value }` when no browser is needed. */
export function reading(probe, kept) {
    if (probe.variant === 'At') {
        const inner = reading(probe.inner, kept);
        const pick = (v) => probe.path.split('.').reduce((a, key) => a?.[key], v) ?? null;
        return 'value' in inner ? { value: pick(inner.value) } : { expr: inner.expr, post: (v) => pick(inner.post(v)) };
    }
    if (HERE[probe.variant]) return { value: HERE[probe.variant](probe, kept) };
    if (!PAGE[probe.variant]) throw new Error(`no probe ${probe.variant}`);
    return { expr: PAGE[probe.variant](probe, kept), post: (v) => v ?? null };
}

/** Read a probe once on driver `d`. */
export async function read(d, probe, kept) {
    const r = reading(probe, kept);
    return 'value' in r ? r.value : r.post(await d.eval(r.expr, true));
}

/** Does value `v` pass the expectation `want`? */
export function passes(v, want, kept) {
    switch (want.variant) {
        case 'True': return v === true;
        case 'False': return v === false;
        case 'Null': return v === null;
        case 'Truthy': return !!v;
        case 'Eq': return v === argOf(want.text, kept);
        case 'Num': return v === want.n;
        case 'Like': return typeof v === 'string' && new RegExp(want.re).test(v);
        case 'AtLeast': return typeof v === 'number' && v >= want.n;
        case 'Count': return Array.isArray(v) && v.length === want.n;
        case 'Any': return Array.isArray(v) && v.some((x) => passes(x, want.inner, kept));
        case 'Not': return !passes(v, want.inner, kept);
        default: throw new Error(`no expectation ${want.variant}`);
    }
}

/** A probe or an expectation in a few words, for a FAIL line. */
export function words(x) {
    const { variant, ...rest } = x;
    const parts = Object.values(rest).map((v) => (v && typeof v === 'object' ? (v.variant ? words(v) : js(v)) : js(v)));
    return parts.length ? `${variant}(${parts.join(', ')})` : variant;
}
