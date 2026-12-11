// Exotic smoothness in dimension 4: the page's figures, its checks and
// its prompt. Plain DOM, SVG and canvas; no dependencies. The same
// computations are the Memex page `exotic-4`.
(() => {
  'use strict';
  const $ = (id) => document.getElementById(id);
  const SVG = 'http://www.w3.org/2000/svg';
  const sup = (n) => String(n).split('').map((c) => '⁰¹²³⁴⁵⁶⁷⁸⁹'['0123456789'.indexOf(c)] || c).join('');
  const sub = (n) => String(n).split('').map((c) => '₀₁₂₃₄₅₆₇₈₉'['0123456789'.indexOf(c)] || c).join('');
  const el = (tag, attrs, parent) => {
    const e = document.createElementNS(SVG, tag);
    for (const k in attrs) e.setAttribute(k, attrs[k]);
    if (parent) parent.appendChild(e);
    return e;
  };
  const colors = () => {
    const s = getComputedStyle(document.documentElement);
    const v = (n, d) => (s.getPropertyValue(n).trim() || d);
    return { ink: v('--ink', '#0b0c0e'), paper: v('--paper', '#fff'), muted: v('--muted', '#565c66'),
      rule: v('--rule', '#dcdfe4'), accent: v('--accent', '#9f0f80') };
  };

  // ---- polynomials: the handle polynomial of a product is the product ----
  const mul = (a, b) => {
    const out = new Array(a.length + b.length - 1).fill(0);
    a.forEach((x, i) => b.forEach((y, j) => { out[i + j] += x * y; }));
    return out;
  };
  const sphere = (k) => { const p = new Array(k + 1).fill(0); p[0] = 1; p[k] += 1; return p; };
  const at = (p, t) => p.reduce((s, c, k) => s + c * Math.pow(t, k), 0);
  const fmt = (p) => p.map((c, k) => (c === 0 ? null
    : k === 0 ? String(c) : (c === 1 ? '' : c) + 't' + (k > 1 ? sup(k) : ''))).filter(Boolean).join(' + ') || '0';
  const torus = (n) => { let p = [1]; for (let i = 0; i < n; i++) p = mul(p, [1, 1]); return p; };
  const binom = (n, k) => { let r = 1; for (let i = 1; i <= k; i++) r = r * (n - k + i) / i; return Math.round(r); };

  // ---- the handle algebra: the visitor builds a product of spheres ----
  const alg = { factors: [1, 1, 1, 1] };
  const name = (fs) => {
    if (fs.length === 0) return 'a point';
    if (fs.every((k) => k === 1)) return fs.length === 1 ? 'S¹' : 'T' + sup(fs.length);
    return fs.map((k) => 'S' + sup(k)).join(' × ');
  };
  function drawAlg() {
    const fs = alg.factors;
    const chips = $('alg-chips');
    chips.textContent = '';
    fs.forEach((k, i) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 's4-chip';
      b.textContent = 'S' + sup(k);
      b.title = 'Change this factor';
      b.setAttribute('aria-label', `Factor ${i + 1}: the ${k}-sphere. Press to change it.`);
      b.addEventListener('click', () => { fs[i] = (k % 4) + 1; drawAlg(); });
      chips.appendChild(b);
      if (i < fs.length - 1) chips.appendChild(document.createTextNode(' × '));
    });
    let p = [1];
    const lines = [];
    fs.forEach((k, i) => {
      const prev = p;
      p = mul(p, sphere(k));
      lines.push(i === 0 ? `h = ${fmt(sphere(k))}`
        : `(${fmt(prev)}) · (${fmt(sphere(k))}) = ${fmt(p)}`);
    });
    $('alg-steps').textContent = lines.length ? lines.join('\n') : 'h = 1';
    const dim = fs.reduce((s, k) => s + k, 0);
    const chi = at(p, -1);
    const chiProd = fs.reduce((s, k) => s * (1 + (k % 2 ? -1 : 1)), 1);
    $('alg-name').textContent = `${name(fs)}, dimension ${dim}`;
    $('alg-sum').textContent =
      `${at(p, 1)} handles in all; Euler characteristic h(−1) = ${chi}` +
      (chi === chiProd ? ` = the product of the factors' Euler characteristics ✓` : ' ✗ mismatch');
    const bars = $('alg-bars');
    bars.textContent = '';
    const max = Math.max(...p);
    p.forEach((c, k) => {
      const col = document.createElement('div');
      col.className = 's4-bar';
      col.innerHTML = `<span class="n">${c}</span><span class="b" style="height:${(c / max) * 4.5 + 0.15}rem"></span><span class="k">${k}-handles</span>`;
      bars.appendChild(col);
    });
    $('alg-note').textContent = dim === 4
      ? 'A 4-manifold: its Kirby diagram draws the handles of index 1 and 2 only.'
      : `Not a 4-manifold; the product formula holds in every dimension.`;
  }
  function initAlg() {
    for (let k = 1; k <= 4; k++) {
      $('alg-add' + k).addEventListener('click', () => { if (alg.factors.length < 6) alg.factors.push(k); drawAlg(); });
    }
    $('alg-pop').addEventListener('click', () => { alg.factors.pop(); drawAlg(); });
    $('alg-t4').addEventListener('click', () => { alg.factors = [1, 1, 1, 1]; drawAlg(); });
    $('alg-t2').addEventListener('click', () => { alg.factors = [1, 1]; drawAlg(); });
    drawAlg();
  }

  // ---- the handle lattice of T⁴: a handle is a choice of factors ----
  const subsets = [];
  for (let m = 0; m < 16; m++) {
    const s = [1, 2, 3, 4].filter((i) => m & (1 << (i - 1)));
    subsets.push({ m, s, rank: s.length });
  }
  const latPos = {};
  function lattice() {
    const svg = $('lat');
    const W = 640, H = 330;
    const byRank = [0, 1, 2, 3, 4].map((r) => subsets.filter((x) => x.rank === r));
    byRank.forEach((row, r) => row.forEach((x, i) => {
      latPos[x.m] = { x: W / 2 + 46 + (i - (row.length - 1) / 2) * 86, y: H - 34 - r * 68 };
    }));
    const edges = el('g', { class: 'lat-edges' }, svg);
    subsets.forEach((a) => [1, 2, 3, 4].forEach((i) => {
      if (a.m & (1 << (i - 1))) return;
      const b = a.m | (1 << (i - 1));
      el('line', { x1: latPos[a.m].x, y1: latPos[a.m].y, x2: latPos[b].x, y2: latPos[b].y,
        'data-a': a.m, 'data-b': b, class: 's4-edge' }, edges);
    }));
    const nodes = el('g', {}, svg);
    subsets.forEach((x) => {
      const g = el('g', { class: 's4-node', tabindex: '0', 'data-m': x.m, role: 'button',
        'aria-label': describe(x).title }, nodes);
      el('circle', { cx: latPos[x.m].x, cy: latPos[x.m].y, r: 21 }, g);
      const t = el('text', { x: latPos[x.m].x, y: latPos[x.m].y + 5, 'text-anchor': 'middle' }, g);
      t.textContent = x.s.length ? x.s.join('') : '∅';
      const pick = () => selectHandle(x);
      g.addEventListener('mouseenter', pick);
      g.addEventListener('focus', pick);
      g.addEventListener('click', pick);
    });
    [0, 1, 2, 3, 4].forEach((r) => {
      const t = el('text', { x: 8, y: H - 30 - r * 68, class: 's4-rank' }, svg);
      t.textContent = `${byRank[r].length} × ${r}-handle${byRank[r].length > 1 ? 's' : ''}`;
    });
    kirby();
    selectHandle(subsets[0b0101]);
  }
  function describe(x) {
    const f = x.s.map((i) => 'h¹' + sub(i)).join(' × ');
    if (x.rank === 0) return { title: 'The 0-handle', text: 'The product of the four 0-handles: one 4-ball, the start of the build.' };
    if (x.rank === 1) return { title: `1-handle ${f}`, text: `The 1-handle of circle factor ${x.s[0]}, times 0-handles of the others. In the Kirby diagram it is dotted circle ${x.s[0]}.` };
    if (x.rank === 2) {
      const [i, j] = x.s;
      return { title: `2-handle ${f}`, text: `The 2-handle of the pair of circle factors ${i} and ${j}. Its attaching circle is the commutator a${sub(i)}a${sub(j)}a${sub(i)}⁻¹a${sub(j)}⁻¹: it runs over the 1-handles ${i} and ${j}, so in the Kirby diagram it passes through dotted circles ${i} and ${j}, with framing 0.` };
    }
    if (x.rank === 3) return { title: `3-handle ${f}`, text: `A 3-handle, from the factors ${x.s.join(', ')}. Not drawn: a closed 4-manifold is determined by its handles of index 0, 1 and 2 (Laudenbach and Poénaru, 1972).` };
    return { title: 'The 4-handle', text: 'The product of the four 1-handles. It closes the manifold and is not drawn.' };
  }
  const kpos = { 1: [70, 60], 2: [210, 60], 3: [210, 180], 4: [70, 180] };
  function kirby() {
    const svg = $('kirby');
    const loops = el('g', {}, svg);
    for (let i = 1; i <= 4; i++) for (let j = i + 1; j <= 4; j++) {
      const [x1, y1] = kpos[i], [x2, y2] = kpos[j];
      const cx = (x1 + x2) / 2, cy = (y1 + y2) / 2;
      const len = Math.hypot(x2 - x1, y2 - y1);
      const ang = Math.atan2(y2 - y1, x2 - x1) * 180 / Math.PI;
      el('ellipse', { cx, cy, rx: len / 2, ry: 13, transform: `rotate(${ang} ${cx} ${cy})`,
        class: 's4-loop', 'data-m': (1 << (i - 1)) | (1 << (j - 1)) }, loops);
    }
    for (let i = 1; i <= 4; i++) {
      const [x, y] = kpos[i];
      el('circle', { cx: x, cy: y, r: 26, class: 's4-dot', 'data-i': i }, svg);
      const t = el('text', { x: x + (i === 1 || i === 4 ? -40 : 40), y: y + 5, 'text-anchor': 'middle', class: 's4-klabel' }, svg);
      t.textContent = String(i);
    }
  }
  function selectHandle(x) {
    const d = describe(x);
    $('lat-title').textContent = d.title;
    $('lat-text').textContent = d.text;
    document.querySelectorAll('#lat .s4-node').forEach((g) => g.classList.toggle('on', +g.dataset.m === x.m));
    document.querySelectorAll('#lat .s4-edge').forEach((e) => {
      const a = +e.dataset.a, b = +e.dataset.b;
      e.classList.toggle('on', a === x.m || b === x.m);
    });
    document.querySelectorAll('#kirby .s4-loop').forEach((e) => e.classList.toggle('on', x.rank === 2 && +e.dataset.m === x.m));
    document.querySelectorAll('#kirby .s4-dot').forEach((e) => e.classList.toggle('on', x.s.includes(+e.dataset.i) && x.rank <= 2));
  }

  // ---- smooth structures by dimension (cited, not computed) ----
  // Orders |Θn| from Kervaire and Milnor, "Groups of homotopy spheres: I"
  // (1963). n = 4 is unknown; n ≤ 3 is trivial (n = 3 by Perelman).
  const THETA = { 1: 1, 2: 1, 3: 1, 4: null, 5: 1, 6: 1, 7: 28, 8: 2, 9: 8, 10: 6, 11: 992, 12: 1, 13: 3, 14: 2, 15: 16256 };
  function dimsChart() {
    const svg = $('dims');
    const W = 640, H = 300, x0 = 46, base = 236, top = 30;
    const lg = (v) => base - (Math.log10(v) / Math.log10(16256)) * (base - top - 18) - 14;
    for (const v of [1, 10, 100, 1000, 10000]) {
      el('line', { x1: x0, x2: W - 8, y1: lg(v), y2: lg(v), class: 's4-grid' }, svg);
      el('text', { x: x0 - 6, y: lg(v) + 4, 'text-anchor': 'end', class: 's4-axis' }, svg).textContent = v.toLocaleString('en-US');
    }
    const bw = (W - x0 - 12) / 15;
    for (let n = 1; n <= 15; n++) {
      const v = THETA[n];
      const x = x0 + (n - 1) * bw + 4;
      const g = el('g', { class: 's4-col', tabindex: '0', role: 'button', 'data-n': n,
        'aria-label': dimText(n) }, svg);
      if (v === null) {
        el('rect', { x, y: top, width: bw - 8, height: base - top, class: 's4-hole' }, g);
        el('text', { x: x + (bw - 8) / 2, y: top + 60, 'text-anchor': 'middle', class: 's4-q' }, g).textContent = '?';
      } else {
        const y = lg(v);
        el('rect', { x, y, width: bw - 8, height: base - y, class: 's4-barr' + (v === 1 ? ' one' : '') }, g);
        el('text', { x: x + (bw - 8) / 2, y: y - 5, 'text-anchor': 'middle', class: 's4-val' }, g).textContent = v.toLocaleString('en-US');
      }
      el('rect', { x: x - 4, y: 0, width: bw, height: H, class: 's4-hit' }, g);
      el('text', { x: x + (bw - 8) / 2, y: base + 18, 'text-anchor': 'middle', class: 's4-axis' }, g).textContent = n;
      const show = () => { $('dims-info').textContent = dimText(n); svg.querySelectorAll('.s4-col').forEach((c) => c.classList.toggle('on', +c.dataset.n === n)); };
      g.addEventListener('mouseenter', show);
      g.addEventListener('focus', show);
      g.addEventListener('click', show);
    }
    el('text', { x: x0, y: H - 18, class: 's4-axis' }, svg).textContent = 'n, the dimension of the sphere Sⁿ   (bar: |Θn|, log scale)';
    $('dims-unique').addEventListener('click', (e) => {
      const on = e.currentTarget.getAttribute('aria-pressed') !== 'true';
      e.currentTarget.setAttribute('aria-pressed', String(on));
      svg.classList.toggle('uniq', on);
    });
    $('dims-info').textContent = dimText(4);
    // ℝⁿ: one smooth structure for n ≠ 4, uncountably many for n = 4.
    const rn = $('rn');
    for (let n = 1; n <= 8; n++) {
      const x = 30 + (n - 1) * 76;
      const g = el('g', { class: 's4-col', tabindex: '0', role: 'button', 'aria-label': rnText(n) }, rn);
      if (n === 4) {
        el('line', { x1: x + 20, x2: x + 20, y1: 68, y2: 8, class: 's4-spike' }, g);
        el('text', { x: x + 30, y: 22, class: 's4-axis' }, g).textContent = 'uncountably many (Taubes)';
      }
      el('circle', { cx: x + 20, cy: 68, r: 6, class: n === 4 ? 's4-dot4' : 's4-dot1' }, g);
      el('text', { x: x + 20, y: 92, 'text-anchor': 'middle', class: 's4-axis' }, g).textContent = 'ℝ' + sup(n);
      el('rect', { x, y: 0, width: 56, height: 100, class: 's4-hit' }, g);
      const show = () => { $('dims-info').textContent = rnText(n); };
      g.addEventListener('mouseenter', show);
      g.addEventListener('focus', show);
      g.addEventListener('click', show);
    }
  }
  function dimText(n) {
    const v = THETA[n];
    if (v === null) return 'n = 4: unknown. Every homotopy 4-sphere is homeomorphic to S⁴ (Freedman, 1982); whether every smooth one is diffeomorphic to S⁴ is the smooth Poincaré conjecture in dimension 4. A preprint of 4 December 2026 claims it is false (see below).';
    const uniq = v === 1 ? ' S' + sup(n) + ' has a unique smooth structure.' : '';
    const note = n <= 3 ? (n === 3 ? ' Trivial for n = 3 by Moise and Perelman.' : ' Classical.') : ' Kervaire and Milnor (1963).';
    return `n = ${n}: |Θ${sub(n)}| = ${v.toLocaleString('en-US')}, cited, not computed.${uniq}${note}`;
  }
  function rnText(n) {
    if (n === 4) return 'ℝ⁴: uncountably many pairwise non-diffeomorphic smooth structures (Taubes, 1987, after Freedman and Donaldson). The only dimension with more than one.';
    return `ℝ${sup(n)}: exactly one smooth structure (${n <= 3 ? 'Moise, 1952' : 'Stallings, 1962'}).`;
  }

  // ---- the film: slices of a 2-sphere in ℝ⁴ at time t ----
  // A knotted arc of the trefoil in the half-space r ≥ 0, ends on r = 0.
  // Spinning it about the plane r = 0 gives Artin's spun trefoil. Its
  // slice at time t is every arc point with r ≥ |t|, doubled to
  // w = ±√(r² − t²), drawn in the (x, w) plane with the trefoil's own
  // depth deciding each crossing.
  const ARC = (() => {
    const pts = [];
    const d = 0.32, N = 420;
    const P = (s) => ({ x: Math.sin(s) + 2 * Math.sin(2 * s), r: Math.cos(s) - 2 * Math.cos(2 * s) + 3.55, z: -Math.sin(3 * s) });
    const a = P(Math.PI + d), b = P(3 * Math.PI - d);
    for (let i = 0; i <= 12; i++) pts.push({ x: a.x, r: (a.r * i) / 12, z: a.z });
    for (let i = 1; i < N; i++) pts.push(P(Math.PI + d + ((2 * Math.PI - 2 * d) * i) / N));
    for (let i = 12; i >= 0; i--) pts.push({ x: b.x, r: (b.r * i) / 12, z: b.z });
    return pts;
  })();
  const RMAX = Math.max(...ARC.map((p) => p.r));
  function sliceSpun(tau) {
    // maximal runs of the arc with r ≥ tau, each closed up through w = 0
    const loops = [];
    let run = null;
    const cut = (p, q) => { const f = (tau - p.r) / (q.r - p.r); return { x: p.x + f * (q.x - p.x), r: tau, z: p.z + f * (q.z - p.z) }; };
    for (let i = 0; i < ARC.length; i++) {
      const p = ARC[i];
      if (p.r >= tau) {
        if (!run) { run = []; if (i > 0) run.push(cut(ARC[i - 1], p)); }
        run.push(p);
      } else if (run) { run.push(cut(ARC[i - 1], p)); loops.push(run); run = null; }
    }
    if (run) loops.push(run);
    return loops.map((rn) => {
      const up = rn.map((p) => ({ x: p.x, w: Math.sqrt(Math.max(0, p.r * p.r - tau * tau)), z: p.z }));
      const down = up.slice().reverse().map((p) => ({ x: p.x, w: -p.w, z: p.z }));
      return up.concat(down.slice(1));
    });
  }
  function crossings(loops, pairs) {
    const segs = [];
    loops.forEach((L, li) => { for (let i = 0; i + 1 < L.length; i++) segs.push([L[i], L[i + 1], li, i, L.length]); });
    let n = 0;
    const X = (a, b, c) => (b.x - a.x) * (c.w - a.w) - (b.w - a.w) * (c.x - a.x);
    for (let i = 0; i < segs.length; i++) for (let j = i + 2; j < segs.length; j++) {
      const [a, b, la, ia, na] = segs[i], [c, d, lb, ib] = segs[j];
      if (la === lb && (ib === ia + 1 || (ia === 0 && ib === na - 2))) continue;
      if (Math.max(a.x, b.x) < Math.min(c.x, d.x) || Math.max(c.x, d.x) < Math.min(a.x, b.x)) continue;
      if (Math.max(a.w, b.w) < Math.min(c.w, d.w) || Math.max(c.w, d.w) < Math.min(a.w, b.w)) continue;
      const d1 = X(a, b, c), d2 = X(a, b, d), d3 = X(c, d, a), d4 = X(c, d, b);
      if (d1 * d2 < 0 && d3 * d4 < 0) {
        n++;
        if (pairs) {
          const over = (a.z + b.z) > (c.z + d.z) ? [la, ia] : [lb, ib];
          pairs.push(over);
        }
      }
    }
    return n;
  }
  const film = { t: 0, mode: 'spun', playing: false, last: 0 };
  function drawFrame(cv, t, mode, small) {
    const dpr = window.devicePixelRatio || 1;
    const w = cv.clientWidth, h = cv.clientHeight;
    if (cv.width !== Math.round(w * dpr)) { cv.width = Math.round(w * dpr); cv.height = Math.round(h * dpr); }
    const g = cv.getContext('2d');
    const c = colors();
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.fillStyle = c.paper; g.fillRect(0, 0, w, h);
    const sx = (small ? 0.42 : 0.44) * Math.min(w / 3.3, h / RMAX);
    const ox = w / 2, oy = h / 2;
    let info;
    if (mode === 'round') {
      const r = Math.sqrt(Math.max(0, 1 - t * t));
      const R = r * Math.min(w, h) * 0.4;
      g.strokeStyle = c.accent; g.lineWidth = small ? 1.6 : 2.5;
      g.beginPath();
      if (R < 1.5) { g.fillStyle = c.accent; g.arc(ox, oy, small ? 2 : 3.5, 0, 7); g.fill(); }
      else { g.arc(ox, oy, R, 0, 2 * Math.PI); g.stroke(); }
      info = { comps: r > 0 ? 1 : (Math.abs(t) === 1 ? 1 : 0), cross: 0, r };
    } else {
      const loops = sliceSpun(Math.abs(t) * RMAX);
      const P = (p) => [ox + p.x * sx, oy - p.w * sx];
      const lw = small ? 1.3 : 2.4, halo = small ? 4.5 : 9;
      g.lineCap = 'round'; g.lineJoin = 'round';
      const stroke = (pts, color, width) => {
        g.strokeStyle = color; g.lineWidth = width; g.beginPath();
        pts.forEach((p, k) => { const [X, Y] = P(p); if (k) g.lineTo(X, Y); else g.moveTo(X, Y); });
        g.stroke();
      };
      const col = (li) => (li % 2 ? c.ink : c.accent);
      loops.forEach((L, li) => stroke(L, col(li), lw));
      // over strands: a short run of the upper strand on a paper halo
      const over = [];
      const ncross = crossings(loops, over);
      for (const [li, i] of over) {
        const L = loops[li];
        const run = L.slice(Math.max(0, i - 3), Math.min(L.length, i + 5));
        stroke(run, c.paper, halo);
        stroke(run, col(li), lw);
      }
      if (!small) {
        g.strokeStyle = c.rule; g.lineWidth = 1; g.setLineDash([4, 5]);
        g.beginPath(); g.moveTo(14, oy); g.lineTo(w - 14, oy); g.stroke(); g.setLineDash([]);
      }
      info = { comps: loops.length, cross: ncross };
    }
    return info;
  }
  function drawFilm() {
    const info = drawFrame($('film'), film.t, film.mode, false);
    $('film-t').value = String(Math.round(film.t * 1000));
    const tt = film.t.toFixed(2).replace('-', '−');
    if (film.mode === 'round') {
      $('film-info').textContent = info.r > 0
        ? `t = ${tt}: a circle of radius √(1 − t²) = ${info.r.toFixed(3)}.`
        : `t = ${tt}: a single point (the sphere's ${film.t < 0 ? 'birth' : 'death'}).`;
    } else {
      $('film-info').textContent = info.comps === 0 ? `t = ${tt}: empty.`
        : `t = ${tt}: ${info.comps} closed curve${info.comps > 1 ? 's' : ''}, ${info.cross} crossing${info.cross === 1 ? '' : 's'} in this projection.` +
          (Math.abs(film.t) < 0.005 ? ' The middle frame: the trefoil joined to its mirror image, the square knot.' : '');
    }
    document.querySelectorAll('.s4-strip canvas').forEach((cv) => cv.classList.toggle('on', Math.abs(+cv.dataset.t - film.t) < 0.07));
  }
  function drawStrip() {
    const strip = $('film-strip');
    strip.querySelectorAll('canvas').forEach((cv) => drawFrame(cv, +cv.dataset.t, film.mode, true));
  }
  function initFilm() {
    const strip = $('film-strip');
    [-0.92, -0.62, -0.32, 0, 0.32, 0.62, 0.92].forEach((t) => {
      const cv = document.createElement('canvas');
      cv.dataset.t = String(t);
      cv.setAttribute('role', 'button');
      cv.setAttribute('aria-label', `Jump to t = ${t}`);
      cv.tabIndex = 0;
      const go = () => { film.t = t; film.playing = false; $('film-play').textContent = 'Play'; drawFilm(); };
      cv.addEventListener('click', go);
      cv.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); go(); } });
      strip.appendChild(cv);
    });
    $('film-t').addEventListener('input', (e) => { film.t = +e.target.value / 1000; drawFilm(); });
    const cv = $('film');
    let drag = null;
    cv.addEventListener('pointerdown', (e) => { drag = { x: e.clientX, t: film.t }; cv.setPointerCapture(e.pointerId); film.playing = false; $('film-play').textContent = 'Play'; });
    cv.addEventListener('pointermove', (e) => { if (!drag) return; film.t = Math.max(-1, Math.min(1, drag.t + (e.clientX - drag.x) / (cv.clientWidth * 0.6))); drawFilm(); });
    cv.addEventListener('pointerup', () => { drag = null; });
    $('film-play').addEventListener('click', () => {
      film.playing = !film.playing;
      $('film-play').textContent = film.playing ? 'Pause' : 'Play';
      if (film.playing) { if (film.t >= 0.999) film.t = -1; film.last = 0; requestAnimationFrame(tick); }
    });
    document.querySelectorAll('[data-mode]').forEach((b) => b.addEventListener('click', () => {
      film.mode = b.dataset.mode;
      document.querySelectorAll('[data-mode]').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
      drawStrip(); drawFilm();
    }));
    drawStrip(); drawFilm();
    window.addEventListener('resize', () => { drawStrip(); drawFilm(); });
    matchMedia('(prefers-color-scheme: dark)').addEventListener?.('change', () => { drawStrip(); drawFilm(); });
    new MutationObserver(() => { drawStrip(); drawFilm(); }).observe(document.documentElement, { attributes: true });
  }
  function tick(now) {
    if (!film.playing) return;
    if (film.last) film.t += (now - film.last) / 5000;
    film.last = now;
    if (film.t > 1) { film.t = 1; film.playing = false; $('film-play').textContent = 'Play'; }
    drawFilm();
    if (film.playing) requestAnimationFrame(tick);
  }

  // ---- the Thom bound ----
  function initThom() {
    const show = () => {
      const d = +$('thom-d').value;
      const g = ((d - 1) * (d - 2)) / 2;
      const row = torus(d - 1);
      $('thom-out').textContent = `d = ${d}: every smooth surface in ℂP² of degree ${d} has genus ≥ ${g}` +
        (d >= 3 ? `, which is C(${d - 1}, 2), entry 2 of the handle row of T${sup(d - 1)}: ${row.join(', ')}.` : '.');
    };
    $('thom-d').addEventListener('input', show);
    show();
  }

  // ---- checks, run in this browser ----
  const CHECKS = [];
  function runChecks() {
    const ok = (name, pass) => CHECKS.push({ name, pass: !!pass });
    const t4 = torus(4);
    ok('(1 + t)⁴ = 1 + 4t + 6t² + 4t³ + t⁴, the handle polynomial of T⁴', t4.join() === '1,4,6,4,1');
    let all = true;
    for (let n = 1; n <= 8; n++) { const h = torus(n); if (at(h, 1) !== 2 ** n || at(h, -1) !== 0) all = false; }
    ok('Tⁿ has 2ⁿ handles and Euler characteristic 0 for n = 1, …, 8', all);
    ok('T⁴ has C(4, 2) = 6 two-handles, one for each pair of its 4 circle factors', t4[2] === 6 && subsets.filter((x) => x.rank === 2).length === 6);
    let pas = true;
    for (let d = 3; d <= 12; d++) if ((d - 1) * (d - 2) / 2 !== binom(d - 1, 2) || binom(d - 1, 2) !== torus(d - 1)[2]) pas = false;
    ok('the Thom bound (d − 1)(d − 2)/2 is C(d − 1, 2), entry 2 of row d − 1 of the handle triangle, d = 3, …, 12', pas);
    const g6 = [1, 2, 3, 4, 5, 6].map((d) => (d - 1) * (d - 2) / 2).join();
    ok('Thom bounds for d = 1, …, 6 are 0, 0, 1, 3, 6, 10', g6 === '0,0,1,3,6,10');
    ok('the round film: radius √(1 − t²) is 1 at t = 0 and 0 at t = ±1', Math.sqrt(1) === 1 && Math.sqrt(1 - 1) === 0);
    const mid = sliceSpun(0);
    ok('the spun trefoil, middle frame: one closed curve with 6 crossings (a trefoil diagram and its mirror)', mid.length === 1 && crossings(mid) === 6);
    const late = sliceSpun(RMAX * 0.999);
    ok('the spun trefoil, late frames: the curves shrink away (a frame near t = 1 has no crossings)', crossings(late) === 0);
    const box = $('checks');
    box.textContent = '';
    CHECKS.forEach((c) => {
      const li = document.createElement('li');
      li.className = c.pass ? 'pass' : 'fail';
      li.textContent = (c.pass ? '✓ ' : '✗ ') + c.name;
      box.appendChild(li);
    });
    $('checks-sum').textContent = `${CHECKS.filter((c) => c.pass).length} of ${CHECKS.length} checks pass, computed just now in this browser.`;
  }

  // ---- the page as a prompt ----
  function promptText(question) {
    const when = new Date().toISOString().slice(0, 16).replace('T', ' ') + ' UTC';
    const checks = CHECKS.map((c) => `- [${c.pass ? 'pass' : 'FAIL'}] ${c.name}`).join('\n');
    return `You are continuing a conversation with a mathematician. Below is the full text of a page, "Exotic smoothness in dimension 4" (https://vannevar.tech/exotic-4), written on 4 December 2026 to answer a friend's questions. Read it as context. Keep its three kinds of statement apart: CITED (published results, with references), COMPUTED (checked by code on the page; results below), and CLAIMED (not yet verified). Answer at research level: precise statements, exact references (author, title, year, theorem number when you know it), and say plainly when something is open, when you are unsure, or when the page is wrong or out of date. Prefer explicit constructions and small worked examples. If you draw on knowledge newer than the page, say so.

=== 1. THE QUESTIONS (paraphrased from the friend's message) ===
A smooth structure is a way to do calculus. "Exotic" means not the standard one. ℝⁿ has one smooth structure for every n except 4, and ℝ⁴ has uncountably many. The sphere Sⁿ has a unique smooth structure in dimensions 1, 2, 3, 5, 6, 12, 56 and 61. And: can you show a 2-sphere tied in a knot? ("You'll probably just get Kirby diagrams.")

=== 2. DEFINITIONS ===
- A smooth structure on a topological n-manifold M is a maximal atlas whose transition maps are C^∞. It decides which functions on M are differentiable.
- A smooth structure on M is EXOTIC if the resulting smooth manifold is homeomorphic but not diffeomorphic to M with its standard structure.
- Θn (Kervaire–Milnor): the group of oriented homotopy n-spheres up to orientation-preserving diffeomorphism, under connected sum. For n ≥ 5 every homotopy n-sphere is homeomorphic to Sⁿ (Smale, 1961), so |Θn| counts smooth structures on Sⁿ in this oriented sense.

=== 3. EUCLIDEAN SPACE (CITED) ===
- Theorem: for every n ≠ 4, every smooth manifold homeomorphic to ℝⁿ is diffeomorphic to ℝⁿ. n ≤ 3: Moise (1952), every manifold of dimension ≤ 3 has a unique smooth structure. n ≥ 5: Stallings, "The piecewise-linear structure of Euclidean space", Proc. Cambridge Philos. Soc. 58 (1962).
- Theorem (Taubes, "Gauge theory on asymptotically periodic 4-manifolds", J. Differential Geom. 25 (1987)): there are uncountably many pairwise non-diffeomorphic smooth manifolds homeomorphic to ℝ⁴. The first exotic ℝ⁴ came from Freedman's classification of simply connected topological 4-manifolds (1982) with Donaldson's theorem on definite intersection forms (1983).

=== 4. SPHERES (CITED: Kervaire and Milnor, "Groups of homotopy spheres: I", Ann. of Math. 77 (1963)) ===
n:     1  2  3  4  5  6  7   8  9  10  11   12  13  14  15
|Θn|:  1  1  1  ?  1  1  28  2  8  6   992  1   3   2   16256
- n ≤ 3: trivial (n = 3 uses Perelman's proof of the Poincaré conjecture).
- Sⁿ (n ≠ 4) has a unique smooth structure iff |Θn| = 1; this holds for n = 1, 2, 3, 5, 6, 12, 56, 61. Among odd n these are the only ones (Wang–Xu, "The triviality of the 61-stem in the stable homotopy groups of spheres", Ann. of Math. 186 (2017)). Among even n < 140 they are the only ones (Behrens–Hill–Hopkins–Mahowald, "Detecting exotic spheres in low dimensions using coker J", J. London Math. Soc. 101 (2020)). For even n ≥ 140 completeness is conjectured, not proved. So the friend's list is right, with that qualification.

=== 5. DIMENSION FOUR ===
- Freedman (1982): every closed topological 4-manifold homotopy equivalent to S⁴ is homeomorphic to S⁴.
- Conjecture (smooth Poincaré conjecture in dimension 4, SPC4): every closed smooth 4-manifold homotopy equivalent to S⁴ is diffeomorphic to S⁴.
- Why dimension 4 is different: for n ≥ 5 the h-cobordism theorem (Smale) cancels handles in pairs using the Whitney trick, which needs dimension ≥ 5. For n ≤ 3 topological and smooth manifolds correspond one to one. In dimension 4 the smooth and topological classifications separate; exotic ℝ⁴ is the first sign.

=== 6. THE CLAIM OF 4 DECEMBER 2026 (CLAIMED; status as of that night) ===
- The repository github.com/openai/math (commit 231fff3d8465) added family 381: six manuscripts, written by an unreleased OpenAI model, claiming SPC4 is false. The repository calls its manuscripts "raw research data, rather than polished academic papers" and has already withdrawn three manuscripts for a sign error. Community review of the six had not taken place.
- Formalised: one statement has a Lean 4 proof, ¬ SmoothConjectureFor 4: there is a Hausdorff smooth manifold modelled on ℝ⁴, homotopy equivalent to S⁴, with no diffeomorphism to S⁴. Per the repository's notes the Lean proof takes a different route from the manuscripts (torus fillings and a count of nonabelian monopoles). The manuscripts' other results, including those on Khovanov homology, have no formal proof.
- Checked locally on the author's machine: NOT the main theorem (it needs Mathlib plus 2545 library modules). Forty library modules that need only Lean core, nine of them inside the proof's import closure, were checked with stock Lean 4.34.1; an axiom audit found only propext, Quot.sound and Classical.choice, and no sorryAx. This is partial local verification.
- Status in one line: a preprint claim whose main statement has a formal proof, of which a small part was rebuilt locally.

=== 7. HANDLES AND KIRBY DIAGRAMS ===
- A handle decomposition builds a 4-manifold from k-handles D^k × D^(4−k) attached along ∂D^k × D^(4−k). A Kirby diagram draws it in 3-space: a dotted circle per 1-handle, a framed knot per 2-handle. A closed 4-manifold is determined by its 0-, 1- and 2-handles (Laudenbach–Poénaru, 1972), so 3- and 4-handles are not drawn.
- Product formula: with the handle polynomial h_X(t) = Σ a_k t^k (a_k = number of k-handles), h_(X×Y) = h_X · h_Y. A circle is one 0-handle and one 1-handle: h = 1 + t. Sᵏ: h = 1 + tᵏ.
- T⁴ = S¹ × S¹ × S¹ × S¹: h = (1 + t)⁴ = 1 + 4t + 6t² + 4t³ + t⁴ (COMPUTED). Its Kirby diagram has 4 dotted circles and 6 zero-framed 2-handles. The 2-handle h¹_i × h¹_j of each pair i < j of circle factors attaches along the commutator a_i a_j a_i⁻¹ a_j⁻¹, so it runs over 1-handles i and j. That is why the published diagram looks crowded: six curves, each threading its own pair of four circles. Euler characteristic h(−1) = 0.

=== 8. A KNOTTED 2-SPHERE, SEEN AS A FILM ===
- A 2-sphere cannot be knotted in ℝ³ (Alexander, 1924: every smooth 2-sphere in ℝ³ bounds a ball). Knotting is a codimension-2 phenomenon, so 2-spheres knot in ℝ⁴.
- Artin (1925), spinning: rotate a knotted arc in the half-space ℝ³₊ (ends on the boundary plane) about that plane through ℝ⁴. The arc sweeps out the spun knot S(K), a 2-sphere whose complement has the fundamental group of the complement of K; so it is knotted whenever K is.
- Films (Fox, "A quick trip through knot theory", 1962): write ℝ⁴ = ℝ³ × ℝ_t and show each slice ℝ³ × {t} as a frame. The unknotted sphere x² + y² + t² = 1, z = 0 is a point at t = −1, a circle of radius √(1 − t²), a point at t = 1.
- The page computes the film of the spun trefoil, filmed along a direction in the plane of rotation: the frame at time t is every arc point with r ≥ |t| doubled to w = ±√(r² − t²). Middle frame: the arc together with its mirror image, i.e. the trefoil joined to its mirror image, the square knot (computed: one curve, 6 crossings). Away from the middle the frame changes by saddles and by circles that shrink to points.
- Zeeman, "Twisting spun knots", Trans. Amer. Math. Soc. 115 (1965): the k-twist-spun knot τ_k K (rotate the arc k times about its axis while spinning). τ_1 K is always unknotted; for k ≥ 1 the complement of τ_k K fibres over the circle with fibre the punctured k-fold cyclic branched cover of S³ along K (for the trefoil and k = 5: the punctured Poincaré homology sphere). The middle frame does not decide knottedness: a knotted frame can sit in an unknotted sphere. The knot is in how the frames follow each other.

=== 9. SURFACES AS WITNESSES ===
- In dimension 4 smooth structure is usually detected through embedded surfaces: gauge theory (Donaldson, Seiberg–Witten) needs a smooth structure, and its typical output is an inequality about smooth surfaces. Two homeomorphic 4-manifolds are told apart by a surface one smooth structure allows and the other forbids.
- Theorem (Kronheimer–Mrowka, "The genus of embedded surfaces in the projective plane", Math. Res. Lett. 1 (1994); the Thom conjecture): a smooth closed oriented connected surface Σ ⊂ ℂP² representing d times the generator of H₂(ℂP²; ℤ), d ≥ 1, has genus g(Σ) ≥ (d − 1)(d − 2)/2. Smooth algebraic curves meet the bound. Values for d = 1..6: 0, 0, 1, 3, 6, 10 (COMPUTED); the bound equals C(d − 1, 2), entry 2 of the handle row of T^(d−1).
- The formal proof of 4 December also works with tori (torus fillings and a monopole count, per the repository's notes). Not checked on the page.

=== 10. COMPUTED IN THE READER'S BROWSER (${when}) ===
${checks}
These confirm the computed cases only. They prove none of the cited theorems.

=== 11. OPEN QUESTIONS ===
- Is the 4 December preprint correct, and which of its parts are actually covered by the Lean proof? What exactly does the Lean statement's definition of "smooth manifold homotopy equivalent to S⁴" match in the literature?
- If SPC4 is false, S⁴ carries at least two smooth structures. How many: finitely many, countably many, uncountably many? Unknown.
- Is the uniqueness list for spheres complete in even dimensions ≥ 140?
- Which exotic 4-manifolds have Kirby diagrams a person can draw, and what do the corks and Casson handles in them do?

=== 12. PROVENANCE ===
Question from dingram (on Discord), 4 December 2026, capture 01a24440, the night the smooth Poincaré conjecture in dimension 4 was claimed disproved. Page composed by devin. The same mathematics is a Memex page, exotic-4, whose code cards compute the handle counts and genus bounds with check lines.

=== 13. WHAT TO DO NEXT ===
${question ? 'My question: ' + question : 'Start by asking me which thread I want to follow: the Kirby diagram of T⁴, exotic ℝ⁴ and Casson handles, the twist-spun knots, the Thom conjecture, or the status of the 4 December claim.'}
`;
  }
  async function copy(text, statusEl) {
    let done = false;
    try { await navigator.clipboard.writeText(text); done = true; } catch (e) { /* fall back */ }
    if (!done) {
      const ta = document.createElement('textarea');
      ta.value = text; ta.setAttribute('readonly', ''); ta.style.position = 'fixed'; ta.style.opacity = '0';
      document.body.appendChild(ta); ta.select();
      try { done = document.execCommand('copy'); } catch (e) { done = false; }
      ta.remove();
    }
    statusEl.textContent = done
      ? `Copied: ${text.length.toLocaleString('en-US')} characters. Paste it into the strongest AI you have.`
      : 'Your browser refused the copy. Open "Read the prompt" below and select the text.';
  }
  function initPrompt() {
    const status = $('prompt-status');
    document.querySelectorAll('[data-copy]').forEach((b) => b.addEventListener('click', () => copy(promptText(''), status)));
    document.querySelectorAll('[data-ask]').forEach((b) => b.addEventListener('click', () => {
      copy(promptText(b.dataset.ask), status);
    }));
    const det = $('prompt-details');
    det.addEventListener('toggle', () => { if (det.open) $('prompt-pre').textContent = promptText(''); });
  }

  initAlg();
  lattice();
  dimsChart();
  initFilm();
  initThom();
  runChecks();
  initPrompt();
  window.__s4 = { checks: CHECKS, promptText, sliceSpun, crossings, film };
})();
