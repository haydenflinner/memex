// performance-console
import { host, page, redraw, call } from 'lit';

const SLOT = 'performance-input';
const HEADER = 't,kind,x,y,card,nx,ny,key,button,target,detail';
let lines = ['idle — record, strike the target, stop and write'];
let rowsCache = [];

function say(line) {
  lines = [...lines.slice(-3), line];
  redraw();
}

function esc(v) { return String(v ?? '-').replace(/[\n\r,]+/g, ' ').trim() || '-'; }

function rowLine(e) {
  return [e.t, e.kind, e.x, e.y, esc(e.card), e.nx, e.ny, esc(e.key), e.button, esc(e.target), esc(e.detail)].join(',');
}

function parseRows(text) {
  const rows = [];
  for (const line of text.split('\n')) {
    const q = line.split(',');
    if (q.length < 11 || q[0] === 't') continue;
    rows.push({ t: Number(q[0]) || 0, kind: q[1], x: Number(q[2]) || 0, y: Number(q[3]) || 0, card: q[4], nx: Number(q[5]) || 0, ny: Number(q[6]) || 0, key: q[7], button: Number(q[8]) || 0, target: q[9], detail: q.slice(10).join(',') });
  }
  return rows;
}

function textFor(rows) {
  return SLOT + '\n' + HEADER + '\n' + rows.map(rowLine).join('\n');
}

async function findCard() {
  const r = await page.read({});
  return (r.cards || []).find((x) => x.kind === 'save' && x.text.split('\n')[0].trim() === SLOT);
}

async function writeRows(rows, note) {
  rowsCache = rows;
  const text = textFor(rows);
  const c = await findCard();
  if (c) await page.write([{ op: 'write', card: c.id, text }]);
  else await page.write([{ op: 'insert', kind: 'save', x: 760, y: 640, text }]);
  say(note || ('wrote ' + rows.length + ' events to ' + SLOT));
}

async function readRows() {
  const c = await findCard();
  rowsCache = c ? parseRows(c.text) : [];
  return rowsCache;
}

export async function record() {
  const r = await host.perf({ op: 'start' });
  say(r.ok ? 'recording real input — strike the target now' : 'record refused: ' + r.error);
  return r;
}

export async function stopWrite() {
  const r = await host.perf({ op: 'stop' });
  if (!r.ok) { say('stop refused: ' + r.error); return r; }
  const pg = await page.read({});
  const consoleCard = (pg.cards || []).find((x) => x.text.startsWith('// performance-console'));
  const events = (r.events || []).filter((e) => e.card !== consoleCard?.id);
  await writeRows(events, 'recorded ' + events.length + ' semantic events (console controls filtered)');
  return r;
}

export async function replay() {
  const rows = await readRows();
  if (!rows.length) { say('nothing to replay'); return { ok: false }; }
  try { await call('performance-target', 'reset'); } catch (e) {}
  const r = await host.perf({ op: 'replay', events: rows, speed: 1.5 });
  say(r.ok ? 'replaying ' + rows.length + ' events — target resets then follows' : 'replay refused: ' + r.error);
  return r;
}

async function transform(fn, note) {
  const rows = await readRows();
  if (!rows.length) { say('no recorded events to edit'); return; }
  for (const e of rows) fn(e);
  rows.sort((a, b) => a.t - b.t);
  await writeRows(rows, note);
}

export async function shiftAll() { await transform((e) => { e.t += 500; }, 'timeline edit: every event +500 ms'); }
export async function compress() { await transform((e) => { e.t = Math.round(e.t / 2); }, 'timeline edit: every event time / 2'); }

export async function pokeRow(i) {
  const rows = await readRows();
  if (!rows[i]) return;
  rows[i].t += 250;
  rows.sort((a, b) => a.t - b.t);
  await writeRows(rows, 'timeline edit: row ' + (i + 1) + ' +250 ms');
}

export function click(x, y) {
  const X = x * 700;
  const Y = y * 260;
  if (Y >= 8 && Y < 44) {
    if (X < 130) void record();
    else if (X < 260) void stopWrite();
    else if (X < 390) void replay();
    else if (X < 520) void shiftAll();
    else void compress();
  } else if (Y >= 112) {
    const i = Math.floor((Y - 112) / 22);
    if (i >= 0 && i < 6) void pokeRow(i);
  }
}

function button(x, label, fill) {
  return [
    { kind: 'rect', x, y: 8, w: 120, h: 36, rx: 8, fill, stroke: [80, 80, 80, 255], stroke_w: 1 },
    { kind: 'text', x: x + 10, y: 25, text: label, size: 14, fill: [24, 24, 24, 255] },
  ];
}

export function view() {
  let out = [
    { kind: 'rect', x: 0, y: 0, w: 700, h: 260, fill: [250, 248, 239, 255] },
    ...button(5, '● record', [255, 214, 214, 255]),
    ...button(135, '■ stop/write', [225, 238, 255, 255]),
    ...button(265, '▶ replay', [229, 245, 226, 255]),
    ...button(395, '+500 ms', [236, 231, 255, 255]),
    ...button(525, 'compress ×½', [255, 238, 213, 255]),
    { kind: 'text', x: 10, y: 66, text: 'editable timeline — click a row to retime it +250 ms; edit the save card directly too', size: 13, fill: [70, 70, 70, 255] },
  ];
  lines.forEach((line, i) => out.push({ kind: 'text', x: 10, y: 88 + i * 14, text: line, size: 11, fill: [38, 42, 48, 255] }));
  const rows = rowsCache.slice(0, 6);
  const end = Math.max(1000, ...rows.map((e) => e.t));
  rows.forEach((e, i) => {
    const y = 112 + i * 22;
    const x = 12 + Math.min(520, (e.t / end) * 520);
    out.push({ kind: 'rect', x: 8, y, w: 680, h: 17, fill: [238, 238, 232, 255] });
    out.push({ kind: 'rect', x, y: y + 2, w: 10, h: 13, fill: [56, 189, 248, 255] });
    out.push({ kind: 'text', x: 545, y: y + 13, text: e.t + ' ms · ' + e.kind, size: 10, fill: [55, 65, 81, 255] });
  });
  return out;
}
