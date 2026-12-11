#!/usr/bin/env node
// import-openbridge.js: the reproducible OpenBridge import.
//
// It fetches ONE pinned npm release of @oicl/openbridge-webcomponents,
// checks its sha512 against the pin, checks that the package says
// Apache-2.0, and writes two things:
//
//   host/web/lessons/obi-kit.lina   a Nina kit: a small icon subset as
//                                    filled polygons, and the day/dusk/
//                                    night/bright colour tokens a conning
//                                    page needs
//   host/web/openbridge/imported.json the same data with its provenance,
//                                    for tools and the compare script
//
// Why this release: OpenBridge licenses each version AGPL-3.0 first and
// Apache-2.0 180 days after it is published (LICENSE.txt in the repo since
// 2026-09-17). Release 2.0.0-next.48 was published to npm on 2026-05-29,
// its package.json says "Apache-2.0", and the repo's LICENSE.TXT at the
// release commit (a1f04f05) is the Apache License 2.0. It is Apache-2.0
// under every reading. A newer version is AGPL until its own change date:
// do not raise the pin without checking that date.
//
//   node openbridge/import-openbridge.js           # writes the outputs
//   node openbridge/import-openbridge.js --check   # fails if they are stale
//
// r[impl applied.conning.import]
// The tarball goes to a fresh temp dir, and nothing in it runs: the script
// reads the icon modules as text and pulls the SVG out of the template
// literal.
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');

export const PIN = {
    pkg: '@oicl/openbridge-webcomponents',
    version: '2.0.0-next.48',
    tarball: 'https://registry.npmjs.org/@oicl/openbridge-webcomponents/-/openbridge-webcomponents-2.0.0-next.48.tgz',
    integrity: 'sha512-uIhMWClDDx1Up+odtoUB+lfzCO3m8+s0PJabFBrky/VcfuTest2YnBEK/C+P4gG2yncNe3JazoHMKlD7Utgdfw==',
    published: '2026-05-29T13:43:47.484Z',
    license: 'Apache-2.0',
    repo: 'https://github.com/Ocean-Industries-Concept-Lab/openbridge-webcomponents',
    commit: 'a1f04f05a986bc40211ed641a8efb3e5a204dffe',
    copyright: 'Copyright (c) OpenBridge Components AS (Ocean Industries Concept Lab)',
};

/// The icon subset: the Nina name, then the OpenBridge file under dist/icons.
/// Keep it small; every icon is page source on every page that uses the kit.
export const ICONS = [
    ['menu', 'icon-menu-iec'],
    ['bell', 'icon-alerts-alarm-twotone'],
    ['muted', 'icon-sound-muted'],
    ['brightness', 'icon-palette-day-bright'],
    ['apps', 'icon-applications'],
    ['conning', 'icon-conning-iec'],
    ['cloudy', 'icon-cloudy'],
    ['thermo', 'icon-temperature-air'],
    ['link', 'icon-link'],
    ['chev3_left', 'icon-chevron-tripple-left'],
    ['chev3_right', 'icon-chevron-tripple-right'],
    ['psv', 'icon-vessel-type-psv-outlined'],
    ['tunnel', 'icon-propulsion-tunnel-thruster'],
    ['azimuth', 'icon-propulsion-azimuth-thruster'],
    ['depth', 'icon-depth'],
    ['wind', 'icon-wind'],
    ['current', 'icon-current'],
    ['gps', 'icon-sensor-gps-full'],
    ['gyro', 'icon-sensor-gyro'],
    ['autopilot', 'icon-command-autopilot'],
    ['route', 'icon-route'],
    ['rot', 'icon-rot'],
    ['sog', 'icon-sog'],
    ['generator', 'icon-diesel-generator'],
    ['engine', 'icon-propulsion-main-engine'],
    ['fuel', 'icon-energy-fuel'],
    ['warning', 'icon-alerts-warning-twotone'],
    ['caution', 'icon-alerts-caution-twotone'],
    ['alarm', 'icon-alarm-unacknowledged-iec'],
    ['ferry', 'icon-ship-carferry'],
    ['car', 'icon-car-google'],
    ['passenger', 'icon-vessel-type-passenger-outlined'],
    ['anchor', 'icon-anchor-iec'],
    ['battery', 'icon-battery-pack-70'],
    ['pitch', 'icon-pitch'],
    ['roll', 'icon-roll'],
    ['sea_temp', 'icon-temperature-water'],
];

/// Icons drawn in layers, each in its own colour token: the Nina name,
/// the module under dist/, and the template variable holding the plain
/// state. Each layer becomes the icon `<name>_<k>`; `obi_layers(name)`
/// lists them with their token. These are the alert-icon component's
/// unacknowledged alarm (red triangle) and warning (orange circle).
export const LAYERED = [
    ['alert_alarm', 'components/alert-icon/icons/icon-alarm-unack', 'alarmUnackA'],
    ['alert_warning', 'components/alert-icon/icons/icon-warning-unack', 'warningUnackA'],
];

/// The colour tokens, by their OpenBridge CSS names. The kit field is the
/// name with `-color` cut and `-` as `_`.
export const TOKENS = [
    'container-global-color',
    'container-background-color',
    'container-section-color',
    'border-outline-color',
    'border-divider-color',
    'element-active-color',
    'element-neutral-color',
    'element-disabled-color',
    'element-active-enhanced-color',
    'instrument-enhanced-primary-color',
    'instrument-enhanced-secondary-color',
    'instrument-enhanced-tertiary-color',
    'instrument-regular-primary-color',
    'instrument-regular-secondary-color',
    'instrument-regular-tertiary-color',
    'instrument-frame-primary-color',
    'instrument-frame-secondary-color',
    'instrument-frame-tertiary-color',
    'instrument-tick-mark-primary-color',
    'instrument-tick-mark-secondary-color',
    'instrument-tick-mark-tertiary-color',
    'instrument-starboard-primary-color',
    'instrument-port-primary-color',
    'alert-alarm-color',
    'alert-warning-color',
    'alert-caution-color',
    'normal-enabled-background-color',
    'normal-enabled-border-color',
    'border-focus-color',
    'on-alarm-color',
    'on-warning-active-color',
];
export const THEMES = ['day', 'dusk', 'night', 'bright'];

// ---- fetch and verify -------------------------------------------------

function fetchTarball() {
    const dir = mkdtempSync(join(tmpdir(), 'openbridge-import-'));
    const tgz = join(dir, 'ob.tgz');
    execFileSync('curl', ['-sSfL', PIN.tarball, '-o', tgz]);
    const got = 'sha512-' + createHash('sha512').update(readFileSync(tgz)).digest('base64');
    if (got !== PIN.integrity) throw new Error(`integrity mismatch: got ${got}, pinned ${PIN.integrity}`);
    execFileSync('tar', ['xzf', tgz, '-C', dir]);
    const pkg = join(dir, 'package');
    const meta = JSON.parse(readFileSync(join(pkg, 'package.json'), 'utf8'));
    if (meta.version !== PIN.version) throw new Error(`version ${meta.version} != pin ${PIN.version}`);
    if (meta.license !== PIN.license) throw new Error(`license ${meta.license} != ${PIN.license}: stop, do not import`);
    return { dir, pkg };
}

// ---- SVG path to polygons ---------------------------------------------

/// Tokenize an SVG path `d`. Numbers may run together (`1.5.5`, `-1-2`).
function tokens(d) {
    const out = [];
    const re = /([MmLlHhVvCcSsQqTtAaZz])|(-?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?)/g;
    let m;
    while ((m = re.exec(d))) out.push(m[1] ?? Number(m[2]));
    return out;
}

/// Flatten a path into closed rings of [x, y] points. Curves are cut into
/// segments no longer than about `tol` viewBox units of chord error.
export function flatten(d, tol = 0.12) {
    const t = tokens(d);
    const rings = [];
    let ring = [];
    let i = 0, cmd = '', x = 0, y = 0, sx = 0, sy = 0, lcx = 0, lcy = 0, lqx = 0, lqy = 0, prev = '';
    const num = () => {
        if (typeof t[i] !== 'number') throw new Error(`path: expected a number at ${i} in ${d.slice(0, 60)}`);
        return t[i++];
    };
    const close = () => {
        if (ring.length > 2) rings.push(ring);
        ring = [];
    };
    const steps = (len) => Math.max(2, Math.min(64, Math.ceil(Math.sqrt(len / tol))));
    const cubic = (x1, y1, x2, y2, x3, y3) => {
        const len = Math.hypot(x1 - x, y1 - y) + Math.hypot(x2 - x1, y2 - y1) + Math.hypot(x3 - x2, y3 - y2);
        const n = steps(len);
        for (let k = 1; k <= n; k++) {
            const s = k / n, u = 1 - s;
            ring.push([u * u * u * x + 3 * u * u * s * x1 + 3 * u * s * s * x2 + s * s * s * x3,
                       u * u * u * y + 3 * u * u * s * y1 + 3 * u * s * s * y2 + s * s * s * y3]);
        }
        x = x3; y = y3;
    };
    const quad = (x1, y1, x2, y2) => {
        const n = steps(Math.hypot(x1 - x, y1 - y) + Math.hypot(x2 - x1, y2 - y1));
        for (let k = 1; k <= n; k++) {
            const s = k / n, u = 1 - s;
            ring.push([u * u * x + 2 * u * s * x1 + s * s * x2, u * u * y + 2 * u * s * y1 + s * s * y2]);
        }
        x = x2; y = y2;
    };
    // SVG implementation notes F.6.5: endpoint to centre parameterization
    const arc = (rx, ry, phi, large, sweep, x2, y2) => {
        if (rx === 0 || ry === 0) { ring.push([x2, y2]); x = x2; y = y2; return; }
        rx = Math.abs(rx); ry = Math.abs(ry);
        const p = (phi * Math.PI) / 180, cp = Math.cos(p), sp = Math.sin(p);
        const dx = (x - x2) / 2, dy = (y - y2) / 2;
        const x1p = cp * dx + sp * dy, y1p = -sp * dx + cp * dy;
        const lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
        if (lam > 1) { rx *= Math.sqrt(lam); ry *= Math.sqrt(lam); }
        const num2 = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
        const den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
        let co = Math.sqrt(Math.max(0, num2 / den));
        if (large === sweep) co = -co;
        const cxp = (co * rx * y1p) / ry, cyp = (-co * ry * x1p) / rx;
        const cx = cp * cxp - sp * cyp + (x + x2) / 2, cy = sp * cxp + cp * cyp + (y + y2) / 2;
        const ang = (ux, uy, vx, vy) => Math.atan2(ux * vy - uy * vx, ux * vx + uy * vy);
        const t1 = ang(1, 0, (x1p - cxp) / rx, (y1p - cyp) / ry);
        let dt = ang((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
        if (!sweep && dt > 0) dt -= 2 * Math.PI;
        if (sweep && dt < 0) dt += 2 * Math.PI;
        const n = steps(Math.abs(dt) * Math.max(rx, ry));
        for (let k = 1; k <= n; k++) {
            const a = t1 + (dt * k) / n;
            ring.push([cx + rx * Math.cos(a) * cp - ry * Math.sin(a) * sp, cy + rx * Math.cos(a) * sp + ry * Math.sin(a) * cp]);
        }
        x = x2; y = y2;
    };
    while (i < t.length) {
        if (typeof t[i] === 'string') cmd = t[i++];
        else if (!cmd) throw new Error('path: data before a command');
        const rel = cmd === cmd.toLowerCase();
        const C = cmd.toUpperCase();
        const ox = rel ? x : 0, oy = rel ? y : 0;
        switch (C) {
            case 'M': {
                close();
                x = ox + num(); y = oy + num(); sx = x; sy = y;
                ring.push([x, y]);
                cmd = rel ? 'l' : 'L'; // later pairs are lines
                break;
            }
            case 'L': x = ox + num(); y = oy + num(); ring.push([x, y]); break;
            case 'H': x = ox + num(); ring.push([x, y]); break;
            case 'V': y = oy + num(); ring.push([x, y]); break;
            case 'C': {
                const a = [ox + num(), oy + num(), ox + num(), oy + num(), ox + num(), oy + num()];
                lcx = a[2]; lcy = a[3];
                cubic(...a);
                break;
            }
            case 'S': {
                const r1 = /[CS]/.test(prev) ? [2 * x - lcx, 2 * y - lcy] : [x, y];
                const a = [ox + num(), oy + num(), ox + num(), oy + num()];
                lcx = a[0]; lcy = a[1];
                cubic(r1[0], r1[1], ...a);
                break;
            }
            case 'Q': {
                const a = [ox + num(), oy + num(), ox + num(), oy + num()];
                lqx = a[0]; lqy = a[1];
                quad(...a);
                break;
            }
            case 'T': {
                const r1 = /[QT]/.test(prev) ? [2 * x - lqx, 2 * y - lqy] : [x, y];
                lqx = r1[0]; lqy = r1[1];
                quad(r1[0], r1[1], ox + num(), oy + num());
                break;
            }
            case 'A': {
                const rx = num(), ry = num(), phi = num(), large = num(), sweep = num();
                arc(rx, ry, phi, large, sweep, ox + num(), oy + num());
                break;
            }
            case 'Z': x = sx; y = sy; close(); break;
            default: throw new Error(`path: command ${cmd}`);
        }
        prev = C;
    }
    close();
    return rings;
}

const area = (r) => {
    let a = 0;
    for (let k = 0; k < r.length; k++) {
        const [x1, y1] = r[k], [x2, y2] = r[(k + 1) % r.length];
        a += x1 * y2 - x2 * y1;
    }
    return a / 2;
};
const inside = ([px, py], r) => {
    let c = false;
    for (let k = 0, j = r.length - 1; k < r.length; j = k++) {
        const [xi, yi] = r[k], [xj, yj] = r[j];
        if ((yi > py) !== (yj > py) && px < ((xj - xi) * (py - yi)) / (yj - yi) + xi) c = !c;
    }
    return c;
};

/// Rings to fill-ready polygons. Nina's renderers fill each `Img::Path`
/// with the nonzero rule and one contour per path, so a hole has to live
/// in its outer ring's path. Every ring's depth is how many other rings
/// contain it. Under even-odd (and under nonzero for these icons, whose
/// holes wind against their outers) an even depth is ink and an odd depth
/// a hole. Each hole is joined into its parent by a zero-width bridge
/// (the keyhole cut), oriented against it, so one contour fills right
/// under either rule.
export function keyhole(rings, rule = 'nonzero') {
    const depth = rings.map((r, k) => rings.filter((o, j) => j !== k && inside(r[0], o)).length);
    const parentOf = (k) => {
        let best = -1, bestA = Infinity;
        rings.forEach((o, j) => {
            if (j !== k && depth[j] === depth[k] - 1 && inside(rings[k][0], o) && Math.abs(area(o)) < bestA) {
                best = j; bestA = Math.abs(area(o));
            }
        });
        return best;
    };
    // Under nonzero a nested ring winding the same way as its parent is
    // more ink, not a hole: such a ring stays its own polygon.
    const isHole = (k) => {
        if (depth[k] % 2 === 0) return false;
        if (rule === 'evenodd') return true;
        const p = parentOf(k);
        return p >= 0 && Math.sign(area(rings[k])) !== Math.sign(area(rings[p]));
    };
    const out = [];
    rings.forEach((r, k) => {
        if (isHole(k)) return;
        let poly = area(r) < 0 ? [...r].reverse() : [...r];
        const holes = rings.map((h, j) => [h, j]).filter(([, j]) => isHole(j) && parentOf(j) === k);
        for (const [h] of holes) {
            const hole = area(h) > 0 ? [...h].reverse() : [...h];
            // bridge from the hole's rightmost point to the nearest outer point
            let hi = 0;
            hole.forEach((p, q) => { if (p[0] > hole[hi][0]) hi = q; });
            let oi = 0, bd = Infinity;
            poly.forEach((p, q) => {
                const dd = Math.hypot(p[0] - hole[hi][0], p[1] - hole[hi][1]);
                if (dd < bd) { bd = dd; oi = q; }
            });
            const hr = [...hole.slice(hi), ...hole.slice(0, hi), hole[hi]];
            poly = [...poly.slice(0, oi + 1), ...hr, ...poly.slice(oi)];
        }
        out.push(poly);
    });
    return out;
}

/// The first `svg\`…\`` template of an icon module, which is the plain
/// (currentColor) variant.
function iconSvg(src) {
    const m = src.match(/this\.icon = svg`([\s\S]*?)`;/);
    if (!m) throw new Error('no svg template');
    return m[1];
}

function iconRings(svg, file) {
    const view = svg.match(/viewBox="0 0 (\d+(?:\.\d+)?) (\d+(?:\.\d+)?)"/);
    if (!view || view[1] !== view[2]) throw new Error(`${file}: expected a square viewBox`);
    const other = svg.match(/<(rect|circle|ellipse|polygon|polyline|line|mask|clipPath|use)\b/);
    if (other) throw new Error(`${file}: <${other[1]}> is not converted; add it before importing this icon`);
    const polys = [];
    for (const m of svg.matchAll(/<path\b([^>]*)\/?>/g)) {
        const attrs = m[1];
        if (/\bstroke="(?!none)/.test(attrs) && /fill="none"/.test(attrs)) throw new Error(`${file}: a stroked path`);
        const d = attrs.match(/\bd="([^"]+)"/)[1];
        const rule = /fill-rule="evenodd"/.test(attrs) ? 'evenodd' : 'nonzero';
        polys.push(...keyhole(flatten(d), rule));
    }
    return { view: Number(view[1]), polys };
}

/// The layers of a multi-colour icon: one entry per path, its polygons and
/// the CSS token its fill names (`style="fill: var(--x)"` or `fill="var(--x)"`).
function layerRings(svg, file) {
    const view = svg.match(/viewBox="0 0 (\d+(?:\.\d+)?) (\d+(?:\.\d+)?)"/);
    if (!view || view[1] !== view[2]) throw new Error(`${file}: expected a square viewBox`);
    const out = [];
    for (const m of svg.matchAll(/<path\b([^>]*)\/?>/g)) {
        const attrs = m[1];
        const role = (attrs.match(/var\(--([a-z-]+)\)/) ?? [])[1];
        if (!role) throw new Error(`${file}: a layer path names no colour token`);
        const rule = /fill-rule="evenodd"/.test(attrs) ? 'evenodd' : 'nonzero';
        out.push({ role, view: Number(view[1]), polys: keyhole(flatten(attrs.match(/\bd="([^"]+)"/)[1]), rule) });
    }
    return out;
}

const round = (v) => Math.round(v * 100) / 100;

function cssTokens(css) {
    const out = {};
    for (const theme of THEMES) {
        const start = css.indexOf(`:root[data-obc-theme="${theme}"] {`);
        if (start < 0) throw new Error(`theme ${theme} missing`);
        const block = css.slice(start, css.indexOf('\n}', start));
        out[theme] = {};
        for (const name of TOKENS) {
            const m = block.match(new RegExp(`--${name}:\\s*rgba?\\(([^)]*)\\);`));
            if (!m) throw new Error(`${theme}: --${name} missing`);
            const [r, g, b, a] = m[1].split(',').map((s) => Number(s.trim()));
            const hex = '#' + [r, g, b].map((v) => v.toString(16).padStart(2, '0')).join('');
            out[theme][name] = a !== undefined && a < 1 ? hex + Math.round(a * 255).toString(16).padStart(2, '0') : hex;
        }
    }
    return out;
}

const field = (name) => name.replace(/-color$/, '').replace(/-/g, '_');

function emitKit(icons, tokens) {
    const L = [];
    L.push('/// obi-kit. GENERATED by host/web/openbridge/import-openbridge.js: do not');
    L.push('/// edit, run the script. A small subset of the OpenBridge icons as filled');
    L.push('/// polygons, and the OpenBridge colour tokens for four palettes.');
    L.push('///');
    L.push(`/// Source: ${PIN.pkg}@${PIN.version} (npm, published ${PIN.published.slice(0, 10)}),`);
    L.push(`/// ${PIN.repo} at ${PIN.commit.slice(0, 10)}.`);
    L.push(`/// ${PIN.copyright}. Licensed under the Apache License 2.0;`);
    L.push('/// the license text is host/web/openbridge/LICENSE-APACHE-openbridge.txt.');
    L.push('/// Changes: SVG paths flattened to polygons, holes joined by keyhole cuts,');
    L.push('/// CSS colours as hex. The icon geometry is otherwise as published.');
    L.push('');
    L.push('/// One icon: its square viewBox side and its polygons, each a flat');
    L.push('/// `[x0, y0, x1, y1, …]` list in viewBox units, y down.');
    L.push('struct Obi { name: str, view: float, polys: [[float]] }');
    L.push('');
    L.push('/// The colours of one OpenBridge palette (the `--*-color` CSS tokens).');
    L.push(`struct ObPalette { name: str, ${TOKENS.map((t) => `${field(t)}: str`).join(', ')} }`);
    L.push('');
    for (const theme of THEMES) {
        const fields = TOKENS.map((t) => `${field(t)} = "${tokens[theme][t]}"`).join(',\n    ');
        L.push(`const OB_${theme.toUpperCase()} = ObPalette {\n    name = "${theme}",\n    ${fields},\n}`);
    }
    L.push('');
    L.push('/// A palette by name; an unknown name is the day palette.');
    L.push('fn ob_palette(name: str) -> ObPalette {');
    L.push('    match name {');
    for (const theme of THEMES.slice(1)) L.push(`        "${theme}" => OB_${theme.toUpperCase()},`);
    L.push('        _ => OB_DAY,');
    L.push('    }');
    L.push('}');
    L.push('');
    for (const ic of icons) {
        const polys = ic.polys.map((p) => '[' + p.flatMap(([x, y]) => [round(x), round(y)]).map((v) => (Number.isInteger(v) ? v.toFixed(1) : String(v))).join(', ') + ']');
        L.push(`/// ${ic.file} (${ic.polys.length} polygons, ${ic.polys.reduce((s, p) => s + p.length, 0)} points)`);
        L.push(`const OBI_${ic.name.toUpperCase()} = Obi { name = "${ic.name}", view = ${ic.view.toFixed(1)}, polys = [\n    ${polys.join(',\n    ')},\n] }`);
    }
    L.push('');
    L.push('/// One layer of a multi-colour icon: the icon that draws it and the');
    L.push('/// OpenBridge token (CSS name) it is filled with.');
    L.push('struct ObiLayer { icon: str, role: str }');
    L.push('');
    L.push('/// The layers of a multi-colour icon, bottom first; none for a plain one.');
    L.push('fn obi_layers(name: str) -> [ObiLayer] {');
    L.push('    match name {');
    for (const [name] of LAYERED) {
        const ls = icons.filter((i) => i.layerOf === name);
        L.push(`        "${name}" => [${ls.map((i) => `ObiLayer { icon = "${i.name}", role = "${i.role}" }`).join(', ')}],`);
    }
    L.push('        _ => [],');
    L.push('    }');
    L.push('}');
    L.push('');
    L.push('/// A palette colour by its OpenBridge CSS token name; an unknown name is');
    L.push('/// the active element colour.');
    L.push('fn ob_token(p: ObPalette, token: str) -> str {');
    L.push('    match token {');
    for (const t of TOKENS) L.push(`        "${t}" => p.${field(t)},`);
    L.push('        _ => p.element_active,');
    L.push('    }');
    L.push('}');
    L.push('');
    L.push('/// The names `obi` answers to.');
    L.push(`const OBI_NAMES = [${icons.map((i) => `"${i.name}"`).join(', ')}]`);
    L.push('');
    L.push('/// An icon by name; an unknown name is an empty icon.');
    L.push('fn obi(name: str) -> Obi {');
    L.push('    match name {');
    for (const ic of icons) L.push(`        "${ic.name}" => OBI_${ic.name.toUpperCase()},`);
    L.push('        _ => Obi { name, view = 24.0, polys = [] },');
    L.push('    }');
    L.push('}');
    L.push('');
    L.push('/// The icon `name` `size` wide with its top-left at `(x, y)`, as polygons');
    L.push('/// of `[x, y]` points in the caller\'s units. Fill each polygon whole: holes');
    L.push('/// are already cut into their outer ring.');
    L.push('fn obi_polys(name: str, x: float, y: float, size: float) -> [[[float]]] {');
    L.push('    let ic = obi(name);');
    L.push('    let k = size / ic.view;');
    L.push('    for p in ic.polys collect {');
    L.push('        for j in 0..(p.len() ~/ 2) collect [x + p[2 * j] * k, y + p[2 * j + 1] * k]');
    L.push('    }');
    L.push('}');
    L.push('');
    L.push('check OBI_NAMES.len() == ' + icons.length);
    L.push('check OBI_NAMES.all(|n| obi(n).polys.len() > 0)');
    L.push('check obi("no such icon").polys.len() == 0');
    L.push('check ob_palette("night").name == "night", ob_palette("?").name == "day"');
    L.push(`check OB_DAY.container_background == "${tokens.day['container-background-color']}"`);
    L.push('check obi_polys("menu", 0.0, 0.0, 48.0).len() == 3');
    L.push('check obi_polys("menu", 10.0, 0.0, 48.0)[0][0][0] == 16.0');
    L.push('check obi_layers("alert_alarm").len() == 2, obi_layers("menu").len() == 0');
    L.push('check ob_token(OB_DAY, "alert-alarm-color") == OB_DAY.alert_alarm');
    L.push('');
    return L.join('\n');
}

export function build() {
    const { dir, pkg } = fetchTarball();
    try {
        const icons = ICONS.map(([name, file]) => {
            const { view, polys } = iconRings(iconSvg(readFileSync(join(pkg, 'dist/icons', `${file}.js`), 'utf8')), file);
            return { name, file, view, polys };
        });
        for (const [name, file, tvar] of LAYERED) {
            const src = readFileSync(join(pkg, 'dist', `${file}.js`), 'utf8');
            const m = src.match(new RegExp(`const ${tvar} = svg\`([\\s\\S]*?)\`;`));
            if (!m) throw new Error(`${file}: no template ${tvar}`);
            layerRings(m[1], file).forEach((l, k) => icons.push({ name: `${name}_${k}`, file: `${file}#${tvar}/${k}`, view: l.view, polys: l.polys, role: l.role, layerOf: name }));
        }
        const tokens = cssTokens(readFileSync(join(pkg, 'dist/openbridge.css'), 'utf8'));
        const kit = emitKit(icons, tokens);
        const json = JSON.stringify({ pin: PIN, tokens, icons: icons.map((i) => ({ name: i.name, file: i.file, role: i.role, view: i.view, polys: i.polys.map((p) => p.map(([x, y]) => [round(x), round(y)])) })) }, null, 1) + '\n';
        return { kit, json };
    } finally {
        rmSync(dir, { recursive: true, force: true });
    }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
    const { kit, json } = build();
    const outs = [[join(web, 'lessons/obi-kit.lina'), kit], [join(here, 'imported.json'), json]];
    if (process.argv.includes('--check')) {
        const stale = outs.filter(([p, s]) => !existsSync(p) || readFileSync(p, 'utf8') !== s).map(([p]) => p);
        if (stale.length) { console.error(`stale: ${stale.join(', ')}; run node openbridge/import-openbridge.js`); process.exit(1); }
        console.log('openbridge import: up to date');
    } else {
        for (const [p, s] of outs) writeFileSync(p, s);
        console.log(`wrote ${outs.map(([p]) => p).join(', ')}`);
    }
}
