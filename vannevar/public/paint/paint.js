// Vannevar Paint: the page. Paint's tools on the surface; the op log
// (oplog.js) underneath shows itself one feature at a time:
//
//   undo three times in a row   -> the History slider (the log is a timeline)
//   drag the History slider     -> Replay (the operations are the artifact)
//   watch a replay to the end   -> the size meter (strokes, not pixels: quota)
//   after the meter             -> Paint together (a second window, same canvas)
//   a second painter's stroke   -> ✓ same picture (convergence, with a shuffle test)
//
// `?reveal=all` shows everything at once, for a talk or the article.
import { OpLog, W, H, blank, render, strokeSegment, flood, opId, hiddenSet, fnv, shuffleTest } from './oplog.js';

const $ = (s) => document.querySelector(s);
const $$ = (s) => [...document.querySelectorAll(s)];

// ---- storage that may not exist (private windows, previews) ----
const store = {
  get(k) { try { return localStorage.getItem(k); } catch { return null; } },
  set(k, v) { try { localStorage.setItem(k, v); } catch { /* per-viewer convenience only */ } },
};

// ---- pictures to trace ----
// memex.svg is the site's own drawing. LIFE's plates are under copyright
// until 2040 and are served at /life/ only by a 'full' build
// (vannevar/site.mjs ESSAY_TEXT), so they are offered only when they load.
const PICTURES = [
  { key: 'memex', name: 'The memex (our drawing)', src: 'memex.svg' },
  { key: 'blank', name: 'Blank', src: '' },
];
const LIFE = [
  ['plate-memex', 'LIFE: the memex'],
  ['plate-memex-in-use', 'LIFE: the memex in use'],
  ['plate-cyclops', 'LIFE: the cyclops camera'],
  ['plate-supersecretary', 'LIFE: the supersecretary'],
  ['plate-thinking', 'LIFE: the thinking machine'],
  ['plate-bush', 'LIFE: Vannevar Bush'],
];

const params = new URLSearchParams(location.search);
const canvasName = () => (location.hash.match(/c=([\w-]+)/) || [, 'memex'])[1];

// ---- state ----
const peer = Math.random().toString(36).slice(2, 8);
let name = canvasName();
let log = new OpLog(peer);
let head = blank(); // the painting now
let view = 0; // how many operations the canvas shows; log.length = now
let tool = 'brush';
let size = 4;
let colour = '#000000';
let pending = null; // the stroke under the pen
let dirtyDuringStroke = false;
let redo = [];
let undoStreak = 0;
let replaying = null;
let joinLam = 0; // the log's clock when this window loaded the canvas

const cv = $('#canvas');
const ctx = cv.getContext('2d');
const img = ctx.createImageData(W, H);

// ---- the reveals ----
const STAGES = ['timeline', 'replay', 'meter', 'together', 'proof'];
const revealed = new Set(JSON.parse(store.get('vpaint:revealed') || '[]'));
if (params.get('reveal') === 'all') STAGES.forEach((s) => revealed.add(s));
const TOLD = {
  timeline: '<b>New: History.</b> The painting is every stroke in order, and undo is one more entry. Drag the slider to go back in time.',
  replay: '<b>New: Replay.</b> The strokes are the painting. Press ▶ and it paints itself again.',
  meter: '<b>New: the size.</b> The painting is kept as its strokes, not its pixels, so it costs what you drew, not how big the canvas is.',
  together: '<b>New: Paint together.</b> Open the same canvas in a second window and paint in both.',
  proof: '<b>Someone else painted.</b> Both copies merged their strokes and drew the same picture. Press ✓ to see why.',
};
function reveal(stage, quiet = false) {
  if (revealed.has(stage)) { applyReveals(); return; }
  revealed.add(stage);
  store.set('vpaint:revealed', JSON.stringify([...revealed]));
  applyReveals(stage);
  if (!quiet) toast(TOLD[stage]);
}
function applyReveals(fresh) {
  const show = (el, on, stage) => {
    if (!el) return;
    const was = el.hidden;
    el.hidden = !on;
    if (was && on && stage === fresh) { el.classList.remove('appear'); void el.offsetWidth; el.classList.add('appear'); }
  };
  show($('[data-history]'), revealed.has('timeline'), 'timeline');
  show($('[data-replay]'), revealed.has('replay'), 'replay');
  show($('[data-meter]'), revealed.has('meter'), 'meter');
  show($('[data-together]'), revealed.has('together'), 'together');
  show($('[data-proofchip]'), revealed.has('proof'), 'proof');
  if (revealed.has('meter')) meterSoon();
}
let toastTimer = 0;
function toast(html) {
  const t = $('[data-toast]');
  t.innerHTML = html;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.textContent = ''; }, 9000);
}

// ---- drawing to the screen ----
let frame = 0;
function show(px) {
  img.data.set(px);
  ctx.putImageData(img, 0, 0);
}
function paintSoon() {
  if (frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    if (view < log.length) show(render(log.sorted, view));
    else show(head);
    syncHistory();
  });
}
function rebuildHead() {
  head = render(log.sorted);
  if (pending) for (let k = 0; k < pending.pts.length / 3; k++) strokeSegment(head, pending, k);
}

function syncHistory() {
  const s = $('[data-scrub]');
  s.max = String(log.length);
  s.value = String(view);
  const back = log.length - view;
  $('[data-when]').textContent = back === 0 ? `now · ${log.length} operations` : `${back} operation${back === 1 ? '' : 's'} ago`;
  $('[data-paper]').classList.toggle('past', view < log.length && !replaying);
}

// ---- the log changes ----
function afterLocal(op) {
  view = log.length;
  broadcast({ type: 'ops', ops: [op] });
  saveSoon();
  stateSoon();
  if (revealed.has('meter')) meterSoon();
}
function receive(ops) {
  let changed = false;
  let foreign = false;
  const wasNow = view >= log.length;
  for (const op of ops) {
    const at = log.apply(op);
    if (at < 0) continue;
    changed = true;
    // a stroke made after this window opened, not the painting it caught up on
    if (op.peer !== peer && op.lam > joinLam) foreign = true;
  }
  if (!changed) return;
  if (pending) dirtyDuringStroke = true;
  rebuildHead();
  if (wasNow || !revealed.has('timeline')) view = log.length;
  paintSoon();
  saveSoon();
  stateSoon();
  if (foreign && peers.size > 0) reveal('proof');
  if (revealed.has('meter')) meterSoon();
}

// ---- pointer ----
function at(e) {
  const r = cv.getBoundingClientRect();
  return [
    Math.max(0, Math.min(W - 1, Math.round(((e.clientX - r.left) / r.width) * W))),
    Math.max(0, Math.min(H - 1, Math.round(((e.clientY - r.top) / r.height) * H))),
  ];
}
function backToNow() {
  if (replaying) stopReplay();
  if (view < log.length) {
    view = log.length;
    toast('Back to now.');
  }
}
cv.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  closeMenus();
  backToNow();
  const [x, y] = at(e);
  if (tool === 'fill') {
    const op = log.local('fill', { color: colour, x, y });
    flood(head, x, y, colour);
    redo = [];
    undoStreak = 0;
    afterLocal(op);
    paintSoon();
    return;
  }
  cv.setPointerCapture(e.pointerId);
  pending = { tool, color: colour, size, pts: [x, y, 0], t0: e.timeStamp };
  dirtyDuringStroke = false;
  strokeSegment(head, pending, 0);
  paintSoon();
});
cv.addEventListener('pointermove', (e) => {
  const [mx, my] = at(e);
  $('[data-pos]').textContent = `${mx}, ${my}px`;
  cursorSoon(mx, my);
  if (!pending) return;
  const evs = e.getCoalescedEvents ? e.getCoalescedEvents() : [e];
  for (const ev of evs.length ? evs : [e]) {
    const [x, y] = at(ev);
    const p = pending.pts;
    const n = p.length;
    if (p[n - 3] === x && p[n - 2] === y) continue;
    p.push(x, y, Math.round(ev.timeStamp - pending.t0));
    strokeSegment(head, pending, p.length / 3 - 1);
  }
  paintSoon();
});
function endStroke() {
  if (!pending) return;
  const { t0, ...body } = pending;
  pending = null;
  const op = log.local('stroke', body);
  redo = [];
  undoStreak = 0;
  if (dirtyDuringStroke) rebuildHead();
  afterLocal(op);
  paintSoon();
}
cv.addEventListener('pointerup', endStroke);
cv.addEventListener('pointercancel', endStroke);
cv.addEventListener('pointerleave', () => { $('[data-pos]').innerHTML = '&nbsp;'; });

// ---- undo and redo: operations, never deletions ----
function undo() {
  backToNow();
  const hidden = hiddenSet(log.sorted);
  for (let i = log.length - 1; i >= 0; i--) {
    const op = log.sorted[i];
    if (op.peer !== peer || (op.kind !== 'stroke' && op.kind !== 'fill')) continue;
    if (hidden.has(opId(op))) continue;
    const u = log.local('undo', { target: opId(op) });
    redo.push(opId(op));
    rebuildHead();
    afterLocal(u);
    paintSoon();
    if (++undoStreak >= 3) reveal('timeline');
    return;
  }
  toast('Nothing of yours to undo.');
}
function redoOne() {
  backToNow();
  const target = redo.pop();
  if (!target) return;
  const r = log.local('redo', { target });
  rebuildHead();
  afterLocal(r);
  paintSoon();
}

// ---- History slider ----
let scrubbed = false;
$('[data-scrub]').addEventListener('input', (e) => {
  if (replaying) stopReplay();
  view = Number(e.target.value);
  scrubbed = true;
  paintSoon();
});
$('[data-scrub]').addEventListener('change', () => {
  if (scrubbed) reveal('replay');
});

// ---- Replay: draw the log again, at the pace it was drawn ----
function startReplay() {
  if (replaying) { stopReplay(); return; }
  if (!log.length) return;
  const px = blank();
  replaying = { i: 0, k: 0, px, wait: 0, last: performance.now() };
  $('[data-replay]').textContent = '■';
  view = 0;
  requestAnimationFrame(tick);
}
const SPEED = 3; // three times as fast as it was drawn
function tick(now) {
  const r = replaying;
  if (!r) return;
  let budget = Math.min(64, now - r.last) * SPEED;
  r.last = now;
  while (budget > 0 && (r.wait > 0 || r.i < log.length)) {
    if (r.wait > 0) { const w = Math.min(r.wait, budget); r.wait -= w; budget -= w; continue; }
    const op = log.sorted[r.i];
    if (op.kind === 'stroke') {
      const n = op.pts.length / 3;
      if (r.k === 0) strokeSegment(r.px, op, 0), (r.k = 1);
      while (r.k < n && budget > 0) {
        const dt = Math.min(48, op.pts[r.k * 3 + 2] - op.pts[(r.k - 1) * 3 + 2]);
        strokeSegment(r.px, op, r.k++);
        budget -= Math.max(1, dt);
      }
      if (r.k >= n) { r.i++; r.k = 0; r.wait = 90; }
    } else if (op.kind === 'fill') {
      flood(r.px, op.x, op.y, op.color);
      r.i++;
      r.wait = 160;
    } else {
      // an undo or a redo: show the painting as it stood after it
      r.px = render(log.sorted, r.i + 1);
      r.i++;
      r.wait = 160;
    }
  }
  view = r.i;
  show(r.px);
  syncHistory();
  if (r.i >= log.length && r.wait <= 0) {
    stopReplay();
    reveal('meter');
    return;
  }
  requestAnimationFrame(tick);
}
function stopReplay() {
  replaying = null;
  $('[data-replay]').textContent = '▶';
  view = log.length;
  paintSoon();
}

// ---- the size meter: quota, made visible ----
let meterTimer = 0;
function meterSoon() {
  clearTimeout(meterTimer);
  meterTimer = setTimeout(meter, 400);
}
const kb = (n) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
async function gz(text) {
  if (typeof CompressionStream === 'undefined') return null;
  const s = new Blob([text]).stream().pipeThrough(new CompressionStream('gzip'));
  return (await new Response(s).arrayBuffer()).byteLength;
}
async function meter() {
  const json = JSON.stringify(log);
  const zipped = await gz(json);
  const png = await new Promise((ok) => {
    const c = document.createElement('canvas');
    c.width = W; c.height = H;
    const g = c.getContext('2d');
    g.fillStyle = '#fff'; g.fillRect(0, 0, W, H);
    g.drawImage(cv, 0, 0);
    c.toBlob((b) => ok(b ? b.size : 0), 'image/png');
  });
  const strokes = log.sorted.filter((o) => o.kind === 'stroke' || o.kind === 'fill').length;
  const logBytes = zipped ?? json.length;
  const per = strokes ? logBytes / strokes : 0;
  // keeper.limits: a page's log is refused past 256 MiB
  const fits = per ? Math.floor((256 * 1048576) / per) : 0;
  const el = $('[data-meter]');
  el.textContent = `${strokes} strokes · ${kb(logBytes)} as strokes · ${kb(png)} as PNG · ${kb(W * H * 4)} as pixels`;
  el.title = fits
    ? `A Memex page keeps the strokes. A page may hold 256 MiB, which is about ${fits.toLocaleString()} strokes like these.${zipped == null ? '' : ' Sizes are gzipped.'}`
    : 'A Memex page keeps the strokes, not the pixels.';
  if (revealed.has('meter') && !revealed.has('together') && strokes > 0) reveal('together', true);
}

// ---- paint together: a second window on the same canvas ----
// BroadcastChannel joins windows of this browser. Across devices the
// same messages would go through a Memex keeper; see the devlog's gap list.
let chan = null;
const peers = new Map(); // peer -> { seen, digest, pix, count }
function openChannel() {
  if (chan) chan.close();
  chan = typeof BroadcastChannel === 'function' ? new BroadcastChannel(`vpaint:${name}`) : null;
  if (!chan) return;
  chan.onmessage = (e) => onMessage(e.data);
  broadcast({ type: 'hello', vv: log.versionVector() });
}
function broadcast(m) {
  if (chan) chan.postMessage({ ...m, from: peer });
}
function onMessage(m) {
  if (!m || m.from === peer) return;
  const known = peers.has(m.from);
  const p = peers.get(m.from) || { seen: 0 };
  p.seen = Date.now();
  peers.set(m.from, p);
  if (!known) {
    peopleSoon();
    reveal('together', true);
  }
  if (m.type === 'hello') {
    const need = log.missing(m.vv || {});
    if (need.length) broadcast({ type: 'ops', ops: need });
    if (!known) broadcast({ type: 'hello', vv: log.versionVector() });
    stateSoon();
  } else if (m.type === 'ops') {
    receive(m.ops);
  } else if (m.type === 'state') {
    Object.assign(p, { digest: m.digest, pix: m.pix, count: m.count });
    proofRows();
  } else if (m.type === 'cursor') {
    drawCursor(m.from, m.x, m.y);
  } else if (m.type === 'bye') {
    peers.delete(m.from);
    drawCursor(m.from, null);
    peopleSoon();
  }
}
const hue = (id) => parseInt(fnv(id).slice(0, 4), 16) % 360;
function peopleSoon() {
  const el = $('[data-people]');
  const n = peers.size + 1;
  el.hidden = peers.size === 0;
  el.innerHTML = [peer, ...peers.keys()].map((id) => `<i style="background:hsl(${hue(id)} 70% 45%)"></i>`).join('') + ` ${n} painting`;
}
let cursorAt = 0;
function cursorSoon(x, y) {
  if (!peers.size) return;
  const now = performance.now();
  if (now - cursorAt < 33) return;
  cursorAt = now;
  broadcast({ type: 'cursor', x, y });
}
function drawCursor(id, x, y) {
  let dot = document.querySelector(`[data-cursor="${id}"]`);
  if (x == null) { dot?.remove(); return; }
  if (!dot) {
    dot = document.createElement('i');
    dot.dataset.cursor = id;
    dot.style.background = `hsl(${hue(id)} 70% 45%)`;
    $('[data-cursors]').append(dot);
  }
  dot.style.left = `${(x / W) * 100}%`;
  dot.style.top = `${(y / H) * 100}%`;
}
setInterval(() => {
  const old = Date.now() - 15000;
  for (const [id, p] of peers) if (p.seen < old) { peers.delete(id); drawCursor(id, null); peopleSoon(); }
  if (peers.size) broadcast({ type: 'state', ...myState() });
}, 5000);
addEventListener('pagehide', () => broadcast({ type: 'bye' }));

// ---- proof panel ----
function myState() {
  return { digest: log.digest(), pix: fnv(head), count: log.length };
}
let stateTimer = 0;
function stateSoon() {
  clearTimeout(stateTimer);
  stateTimer = setTimeout(() => {
    if (peers.size) broadcast({ type: 'state', ...myState() });
    proofRows();
  }, 250);
}
function proofRows() {
  if ($('[data-proof]').hidden) return;
  const me = myState();
  const row = (who, s, colourId) => {
    // a value not heard yet is "…", never a disagreement
    const same = (k) => (who === 'this window' || s[k] == null || s[k] === me[k] ? '' : ' ✗');
    return `<tr><th scope="row"><i style="display:inline-block;width:8px;height:8px;border-radius:50%;background:hsl(${hue(colourId)} 70% 45%)"></i> ${who}</th>`
      + `<td>${s.count ?? '…'}${same('count')}</td><td><code>${s.digest ?? '…'}</code>${same('digest')}</td><td><code>${s.pix ?? '…'}</code>${same('pix')}</td></tr>`;
  };
  $('[data-proof-rows]').innerHTML = row('this window', me, peer)
    + [...peers].map(([id, s]) => row(`painter ${id}`, s, id)).join('');
}

// ---- persistence (this browser only) and the canvas switcher ----
let saveTimer = 0;
function saveSoon() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => store.set(`vpaint:ops:${name}`, JSON.stringify(log)), 300);
}
addEventListener('storage', (e) => {
  if (e.key === `vpaint:ops:${name}` && e.newValue) {
    try { receive(JSON.parse(e.newValue)); } catch { /* a torn write; the channel carries the ops too */ }
  }
});
function load() {
  name = canvasName();
  log = new OpLog(peer);
  redo = [];
  undoStreak = 0;
  peers.clear();
  $('[data-cursors]').textContent = '';
  try {
    for (const op of JSON.parse(store.get(`vpaint:ops:${name}`) || '[]')) log.apply(op);
  } catch { /* start empty */ }
  head = render(log.sorted);
  view = log.length;
  joinLam = log.lam;
  $('[data-name]').textContent = name;
  document.title = `${name} · Vannevar Paint`;
  const pic = name.startsWith('blank') ? PICTURES[1] : [...PICTURES, ...lifePictures].find((p) => p.key === name) || PICTURES[0];
  const t = $('[data-trace]');
  if (pic.src) { t.src = pic.src; t.hidden = !$('[data-tracing]').checked; } else t.hidden = true;
  if (name.startsWith('blank')) t.hidden = true;
  openChannel();
  peopleSoon();
  paintSoon();
  applyReveals();
}
addEventListener('hashchange', load);

let lifePictures = [];
function listPictures() {
  const box = $('[data-pictures]');
  box.textContent = '';
  for (const p of [...PICTURES, ...lifePictures]) {
    const b = document.createElement('button');
    b.type = 'button';
    b.setAttribute('role', 'menuitem');
    b.textContent = p.name;
    b.addEventListener('click', () => { closeMenus(); location.hash = `c=${p.key}`; });
    box.append(b);
  }
}
function probeLife() {
  const probe = new Image();
  probe.onload = () => {
    lifePictures = LIFE.map(([key, label]) => ({ key, name: label, src: `/life/${key}-2x.webp` }));
    listPictures();
    if (lifePictures.some((p) => p.key === name)) load();
  };
  probe.src = '/life/plate-memex-1x.webp';
}

// ---- chrome: tools, sizes, palette, menus, keys ----
const PALETTE = [
  '#000000', '#7f7f7f', '#880015', '#ed1c24', '#ff7f27', '#fff200', '#22b14c', '#00a2e8', '#3f48cc', '#a349a4', '#9f0f80', '#5b3a29', '#1f3b57', '#2e6b4f',
  '#ffffff', '#c3c3c3', '#b97a57', '#ffaec9', '#ffc90e', '#efe4b0', '#b5e61d', '#99d9ea', '#7092be', '#c8bfe7', '#f2b6e0', '#d9c3a5', '#9fb7cf', '#a7d3b8',
];
function setColour(c) {
  colour = c;
  $('[data-current]').style.background = c;
  for (const b of $$('[data-palette] button')) b.setAttribute('aria-checked', String(b.dataset.c === c));
  $('[data-custom]').value = c;
}
for (const c of PALETTE) {
  const b = document.createElement('button');
  b.type = 'button';
  b.dataset.c = c;
  b.style.background = c;
  b.setAttribute('role', 'radio');
  b.setAttribute('aria-label', c);
  b.addEventListener('click', () => setColour(c));
  $('[data-palette]').append(b);
}
$('[data-custom]').addEventListener('input', (e) => setColour(e.target.value));
for (const b of $$('[data-tool]')) {
  b.addEventListener('click', () => {
    tool = b.dataset.tool;
    for (const o of $$('[data-tool]')) o.setAttribute('aria-pressed', String(o === b));
  });
}
for (const b of $$('[data-size]')) {
  b.addEventListener('click', () => {
    size = Number(b.dataset.size);
    for (const o of $$('[data-size]')) o.setAttribute('aria-checked', String(o === b));
  });
}
function closeMenus() {
  for (const d of $$('details.menu[open]')) d.open = false;
}
for (const d of $$('details.menu')) {
  d.addEventListener('toggle', () => { if (d.open) for (const o of $$('details.menu')) if (o !== d) o.open = false; });
}
document.addEventListener('pointerdown', (e) => { if (!e.target.closest('details.menu')) closeMenus(); });
$('[data-tracing]').addEventListener('change', (e) => {
  const t = $('[data-trace]');
  t.hidden = !e.target.checked || name.startsWith('blank') || !t.getAttribute('src');
});

const ACTS = {
  new: () => { location.hash = `c=blank-${Math.random().toString(36).slice(2, 6)}`; },
  save: () => {
    const c = document.createElement('canvas');
    c.width = W; c.height = H;
    const g = c.getContext('2d');
    g.fillStyle = '#fff'; g.fillRect(0, 0, W, H);
    g.drawImage(cv, 0, 0);
    const a = document.createElement('a');
    a.download = `${name}.png`;
    a.href = c.toDataURL('image/png');
    a.click();
  },
  undo,
  redo: redoOne,
  'reveal-all': () => { STAGES.forEach((s) => reveal(s, true)); toast('Everything is showing: History, Replay, the size, Paint together and the proof.'); },
  replay: startReplay,
  together: () => {
    const w = window.open(location.href, '_blank', 'popup,width=900,height=720');
    window.__second = w; // the e2e reads the second painter through this
    if (!w) toast('Open this page in a second window or tab to paint together.');
  },
  proof: () => {
    const p = $('[data-proof]');
    p.hidden = !p.hidden;
    proofRows();
    if (!p.hidden) broadcast({ type: 'hello', vv: log.versionVector() });
  },
  'proof-close': () => { $('[data-proof]').hidden = true; },
  shuffle: () => {
    const out = $('[data-shuffle]');
    out.textContent = 'drawing…';
    setTimeout(() => {
      const t0 = performance.now();
      const r = shuffleTest(log.sorted, head, 12);
      out.textContent = `${r.same} of ${r.trials} random delivery orders drew pixels ${r.hash} (${Math.round(performance.now() - t0)} ms).`;
    }, 20);
  },
};
document.addEventListener('click', (e) => {
  const b = e.target.closest('[data-act]');
  if (!b) return;
  if (b.closest('.drop')) closeMenus();
  ACTS[b.dataset.act]?.();
});
document.addEventListener('keydown', (e) => {
  const mod = e.ctrlKey || e.metaKey;
  if (!mod) return;
  const k = e.key.toLowerCase();
  if (k === 'z' && !e.shiftKey) { e.preventDefault(); undo(); }
  else if (k === 'y' || (k === 'z' && e.shiftKey)) { e.preventDefault(); redoOne(); }
});

// test hook for e2e and the devlog's measurements
// `draw` paints one stroke through the page's own path (the e2e drives the
// second window with it; the first window gets real pointer input).
window.__vpaint = {
  get log() { return log; },
  get head() { return head; },
  get peers() { return peers; },
  get view() { return view; },
  revealed,
  state: () => ({ ...myState(), view, length: log.length, revealed: [...revealed], peers: peers.size }),
  draw(body) {
    backToNow();
    const op = log.local('stroke', body);
    rebuildHead();
    afterLocal(op);
    paintSoon();
    return opId(op);
  },
};

setColour('#000000');
listPictures();
probeLife();
load();
