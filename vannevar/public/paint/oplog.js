// Vannevar Paint: the operation log and the renderer.
//
// The painting is not stored as pixels. It is a set of operations
// (strokes, fills, undos). Every copy of the painting holds a set of
// operations, puts them in one total order, and draws them in that order
// into an RGBA raster. Two copies with the same set of operations draw
// the same pixels, whatever order the operations arrived in.
//
// The order is (lamport, peer, n): a Lamport clock first, then the
// painter's id, then the painter's own counter. This is the order the
// Loro list in a Memex page gives its strokes for the same reason: fill
// and eraser do not commute on pixels, so convergence comes from an
// agreed order, not from commutative paint.
//
// This file has no DOM in it, so `node --test` runs it
// (vannevar/scripts/paint-oplog.test.mjs).

/** An operation. `kind` is `stroke`, `fill`, `undo` or `redo`. */
// stroke: { tool: 'pencil'|'brush'|'eraser', color: '#rrggbb', size, pts: [x, y, dt, ...] }
// fill:   { color, x, y }
// undo / redo: { target: '<op id>' }

export const W = 960;
export const H = 600;

export function opId(op) {
  return `${op.peer}:${op.n}`;
}

function cmp(a, b) {
  if (a.lam !== b.lam) return a.lam - b.lam;
  if (a.peer !== b.peer) return a.peer < b.peer ? -1 : 1;
  return a.n - b.n;
}

export class OpLog {
  constructor(peer) {
    this.peer = peer;
    this.byId = new Map();
    this.sorted = [];
    this.lam = 0;
    this.n = 0;
  }

  /** Make a new local operation, add it, and return it. */
  local(kind, body) {
    const op = { ...body, kind, peer: this.peer, n: ++this.n, lam: ++this.lam };
    this.apply(op);
    return op;
  }

  /**
   * Add an operation from anywhere. Returns the index the operation took
   * in the order, or -1 if the log already had it (apply is idempotent).
   */
  apply(op) {
    const id = opId(op);
    if (this.byId.has(id)) return -1;
    this.byId.set(id, op);
    if (op.lam > this.lam) this.lam = op.lam;
    if (op.peer === this.peer && op.n > this.n) this.n = op.n;
    // binary search for the place in the total order
    let lo = 0;
    let hi = this.sorted.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (cmp(this.sorted[mid], op) < 0) lo = mid + 1;
      else hi = mid;
    }
    this.sorted.splice(lo, 0, op);
    return lo;
  }

  get length() {
    return this.sorted.length;
  }

  /** The highest counter seen for each painter. */
  versionVector() {
    const vv = {};
    for (const op of this.sorted) if (!(vv[op.peer] >= op.n)) vv[op.peer] = op.n;
    return vv;
  }

  /** The operations a peer with version vector `vv` does not have. */
  missing(vv) {
    return this.sorted.filter((op) => !(vv[op.peer] >= op.n));
  }

  /** A short digest of the set of operations (the ids in order). */
  digest() {
    return fnv(this.sorted.map(opId).join(','));
  }

  /** The log as JSON text: what a page would store and sync. */
  toJSON() {
    return this.sorted;
  }
}

/**
 * Which paint operations are hidden by an undo, looking only at the
 * first `upto` operations. An undo hides its target, a redo shows it
 * again; the later of the two wins.
 */
export function hiddenSet(sorted, upto = sorted.length) {
  const hidden = new Set();
  for (let i = 0; i < upto; i++) {
    const op = sorted[i];
    if (op.kind === 'undo') hidden.add(op.target);
    else if (op.kind === 'redo') hidden.delete(op.target);
  }
  return hidden;
}

/** A blank raster: transparent paper, so a tracing can show under it. */
export function blank() {
  return new Uint8ClampedArray(W * H * 4);
}

function rgb(hex) {
  const v = parseInt(hex.slice(1), 16);
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
}

/** Stamp a filled disk. The eraser stamps transparency. */
function disk(px, cx, cy, r, c, erase) {
  const r2 = r * r;
  const x0 = Math.max(0, Math.floor(cx - r));
  const x1 = Math.min(W - 1, Math.ceil(cx + r));
  const y0 = Math.max(0, Math.floor(cy - r));
  const y1 = Math.min(H - 1, Math.ceil(cy + r));
  for (let y = y0; y <= y1; y++) {
    const dy = y + 0.5 - cy;
    for (let x = x0; x <= x1; x++) {
      const dx = x + 0.5 - cx;
      if (dx * dx + dy * dy > r2) continue;
      const i = (y * W + x) * 4;
      if (erase) {
        px[i] = px[i + 1] = px[i + 2] = px[i + 3] = 0;
      } else {
        px[i] = c[0];
        px[i + 1] = c[1];
        px[i + 2] = c[2];
        px[i + 3] = 255;
      }
    }
  }
}

/** The radius a tool paints at for a given size. */
export function radius(tool, size) {
  if (tool === 'pencil') return 0.75;
  if (tool === 'eraser') return size * 2;
  return size;
}

/**
 * Draw the segment from point `k-1` to point `k` of a stroke (or the
 * first dot when k is 0). The live pen and the replay both call this,
 * so what you drew is what every replay draws.
 */
export function strokeSegment(px, op, k) {
  const p = op.pts;
  const c = rgb(op.color);
  const r = radius(op.tool, op.size);
  const erase = op.tool === 'eraser';
  const x1 = p[k * 3];
  const y1 = p[k * 3 + 1];
  if (k === 0) {
    disk(px, x1 + 0.5, y1 + 0.5, r, c, erase);
    return;
  }
  const x0 = p[(k - 1) * 3];
  const y0 = p[(k - 1) * 3 + 1];
  const len = Math.hypot(x1 - x0, y1 - y0);
  const step = Math.max(0.5, r / 2);
  const n = Math.max(1, Math.ceil(len / step));
  for (let s = 1; s <= n; s++) {
    const t = s / n;
    disk(px, x0 + (x1 - x0) * t + 0.5, y0 + (y1 - y0) * t + 0.5, r, c, erase);
  }
}

/** Flood the 4-connected region of exactly the seed's colour. */
export function flood(px, sx, sy, hex) {
  if (sx < 0 || sy < 0 || sx >= W || sy >= H) return;
  const c = rgb(hex);
  const s = (sy * W + sx) * 4;
  const t0 = px[s], t1 = px[s + 1], t2 = px[s + 2], t3 = px[s + 3];
  if (t3 === 255 && t0 === c[0] && t1 === c[1] && t2 === c[2]) return;
  const same = (i) => px[i] === t0 && px[i + 1] === t1 && px[i + 2] === t2 && px[i + 3] === t3;
  const stack = [sx, sy];
  while (stack.length) {
    const y = stack.pop();
    let x = stack.pop();
    let i = (y * W + x) * 4;
    while (x > 0 && same(i - 4)) {
      x--;
      i -= 4;
    }
    let up = false;
    let down = false;
    for (; x < W && same(i); x++, i += 4) {
      px[i] = c[0];
      px[i + 1] = c[1];
      px[i + 2] = c[2];
      px[i + 3] = 255;
      if (y > 0) {
        const u = same(i - W * 4);
        if (u && !up) stack.push(x, y - 1);
        up = u;
      }
      if (y < H - 1) {
        const d = same(i + W * 4);
        if (d && !down) stack.push(x, y + 1);
        down = d;
      }
    }
  }
}

/** Draw one paint operation completely. */
export function drawOp(px, op) {
  if (op.kind === 'stroke') {
    const n = op.pts.length / 3;
    for (let k = 0; k < n; k++) strokeSegment(px, op, k);
  } else if (op.kind === 'fill') {
    flood(px, op.x, op.y, op.color);
  }
}

/**
 * The painting as it stood after the first `upto` operations: every
 * paint operation in that prefix that no undo in that prefix hides.
 */
export function render(sorted, upto = sorted.length, px = blank()) {
  const hidden = hiddenSet(sorted, upto);
  for (let i = 0; i < upto; i++) {
    const op = sorted[i];
    if ((op.kind === 'stroke' || op.kind === 'fill') && !hidden.has(opId(op))) drawOp(px, op);
  }
  return px;
}

/** FNV-1a over a string or bytes, as 8 hex digits. */
export function fnv(data) {
  let h = 0x811c9dc5;
  if (typeof data === 'string') {
    for (let i = 0; i < data.length; i++) {
      h ^= data.charCodeAt(i);
      h = Math.imul(h, 0x01000193);
    }
  } else {
    for (let i = 0; i < data.length; i++) {
      h ^= data[i];
      h = Math.imul(h, 0x01000193);
    }
  }
  return (h >>> 0).toString(16).padStart(8, '0');
}

/** Shuffle a copy of `a` with a seeded generator (mulberry32). */
export function shuffled(a, seed) {
  let s = seed >>> 0;
  const rand = () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const b = a.slice();
  for (let i = b.length - 1; i > 0; i--) {
    const j = Math.floor(rand() * (i + 1));
    [b[i], b[j]] = [b[j], b[i]];
  }
  return b;
}

/**
 * The convergence check the proof panel runs: deliver the same
 * operations in `trials` random orders to fresh logs, draw each, and
 * count how many give the same pixels as `px`.
 */
export function shuffleTest(ops, px, trials = 20) {
  const want = fnv(px);
  let same = 0;
  for (let t = 0; t < trials; t++) {
    const log = new OpLog('check');
    for (const op of shuffled(ops, t + 1)) log.apply(op);
    if (fnv(render(log.sorted)) === want) same++;
  }
  return { same, trials, hash: want };
}
