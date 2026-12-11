// arrangements
import { host, page, redraw } from 'lit';

let lines = ['idle — pick an arrangement'];
let mediaArmed = false;
let notifyArmed = false;
let printArmed = false;
let shareArmed = false;
let journalQ = Promise.resolve();

function say(line) {
  lines = [...lines.slice(-5), line];
  void journal(line);
  redraw();
}

async function journalNow(line) {
  try {
    const r = await page.read({});
    const c = (r.cards || []).find((x) => x.text.startsWith('arrangement_journal'));
    if (!c) return;
    const stamp = new Date().toISOString().slice(11, 19);
    await page.write([{ op: 'write', card: c.id, text: c.text + '\n' + stamp + '  ' + line }]);
  } catch (e) { /* the journal is evidence, not a precondition */ }
}

function journal(line) {
  journalQ = journalQ.then(() => journalNow(line)).catch(() => {});
  return journalQ;
}

async function after(ms, fn, token) {
  const r = await host.after({ ms, fn, token });
  if (!r.ok) say('timer held: ' + r.error);
  return !!r.ok;
}

function rowOf(card, key) {
  for (const line of card.text.split('\n')) {
    const p = line.trim().split(/\s*=\s*/);
    if (p[0] === key) return p.slice(1).join('=').trim();
  }
  return '';
}

function setRow(text, key, value) {
  let seen = false;
  const out = text.split('\n').map((line) => {
    const m = /^(\s*)([A-Za-z_][\w-]*)(\s*=\s*)(.*)$/.exec(line);
    if (m && m[2] === key) {
      seen = true;
      return m[1] + key + m[3] + value;
    }
    return line;
  });
  if (!seen) out.splice(1, 0, key + ' = ' + value);
  return out.join('\n');
}

async function guide(step, need, back) {
  try {
    const r = await page.read({});
    const c = (r.cards || []).find((x) => x.text.startsWith('guided_setup'));
    if (!c) return;
    let text = setRow(c.text, 'step', step);
    text = setRow(text, 'need', need);
    text = setRow(text, 'return', back);
    if (text !== c.text) await page.write([{ op: 'write', card: c.id, text }]);
  } catch (e) {}
}

export function init() { redraw(); }

export async function armNotify() {
  if (notifyArmed) return 'already armed';
  notifyArmed = true;
  say('notify arrangement armed: trigger is a 0.7 s deadline');
  await after(700, 'fireNotify', { run: 'notify-demo' });
  return 'armed';
}

export async function fireNotify(token) {
  const r = await host.notify({ title: 'Nina arrangement', body: 'the demo job is done', tag: 'arrangement-notify-demo' });
  say(r.ok ? 'notify action delivered to the browser' : 'notify action refused: ' + r.error);
  notifyArmed = false;
  return r;
}

export async function armPrint() {
  if (printArmed) return 'already armed';
  printArmed = true;
  say('print arrangement armed: trigger is a 0.7 s deadline');
  await after(700, 'firePrint', { run: 'print-demo' });
  return 'armed';
}

export async function firePrint(token) {
  const r = await host.print({ what: 'page' });
  say(r.ok ? 'print action opened the print dialog' : 'print action refused: ' + r.error);
  printArmed = false;
  return r;
}

export async function armShare() {
  if (shareArmed) return 'already armed';
  shareArmed = true;
  say('share arrangement armed: trigger is a 0.7 s deadline');
  await after(700, 'fireShare', { run: 'share-demo' });
  return 'armed';
}

export async function fireShare(token) {
  const r = await host.share({ title: 'Nina arrangement', text: 'the demo media arrangement finished' });
  say(r.ok ? 'share action completed through ' + r.method : 'share action refused: ' + r.error);
  shareArmed = false;
  return r;
}


export async function armMedia() {
  if (mediaArmed) return 'already watching';
  mediaArmed = true;
  await host.media({ play: true });
  await guide('device-two', 'for this next step you will need a second device', 'watch the clips there, write done = yes, then return here');
  say('media arrangement armed: next step needs a second device');
  await after(400, 'pollMedia', { n: 0 });
  return 'armed';
}

export async function pollMedia(token) {
  if (!mediaArmed) return 'stopped';
  const r = await page.read({});
  const ctl = (r.cards || []).find((x) => x.text.startsWith('media_control'));
  if (!ctl) {
    say('media arrangement stopped: media_control card is missing');
    mediaArmed = false;
    return 'missing';
  }
  const media = await host.media({});
  const vids = media?.videos || [];
  const allEnded = vids.length >= 2 && vids.every((v) => v.ended || (v.duration > 0 && v.currentTime >= v.duration - 0.08));
  if (rowOf(ctl, 'done') !== 'yes' && !allEnded) {
    await after(400, 'pollMedia', { n: (token?.n || 0) + 1 });
    return 'waiting';
  }
  mediaArmed = false;
  await guide('done', 'the second-device step is complete', 'return here — the arrangement fired; edit the cards to twist it');
  const cfg = (r.cards || []).find((x) => x.text.startsWith('media_recipient'));
  const to = cfg ? rowOf(cfg, 'to') : '';
  const n = await host.notify({ title: 'media arrangement', body: 'the watched media queue is done', tag: 'arrangement-media-demo' });
  say(n.ok ? 'media trigger fired; notification delivered' : 'media trigger fired; notification refused: ' + n.error);
  if (to && to !== 'nobody') {
    const sent = await host.note({ to, text: 'the watched media queue is done', pri: 'batch', tag: 'arrangement-media-demo' });
    say(sent.ok ? 'note action delivered to ' + sent.to.slice(0, 8) + '…' : 'note action refused: ' + sent.error);
  } else {
    say('note action surrendered: no recipient configured');
  }
  return 'done';
}

export function click(x, y) {
  // js clicks arrive normalized over the card face: x 0…1, y 0…1.
  if (y >= 8 / 176 && y < 44 / 176) {
    if (x < 168 / 690) void armNotify();
    else if (x < 336 / 690) void armPrint();
    else if (x < 504 / 690) void armShare();
    else void armMedia();
  }
}

function button(x, label, fill) {
  return [
    { kind: 'rect', x, y: 8, w: 158, h: 36, rx: 8, fill, stroke: [80, 80, 80, 255], stroke_w: 1 },
    { kind: 'text', x: x + 12, y: 18, text: label, size: 15, fill: [24, 24, 24, 255] },
  ];
}

export function view() {
  let out = [
    { kind: 'rect', x: 0, y: 0, w: 690, h: 176, fill: [250, 248, 239, 255] },
    ...button(4, 'notify when done', [225, 238, 255, 255]),
    ...button(172, 'print when done', [236, 231, 255, 255]),
    ...button(340, 'share when done', [229, 245, 226, 255]),
    ...button(508, 'watch media done', [255, 238, 213, 255]),
  ];
  lines.forEach((line, i) => out.push({ kind: 'text', x: 10, y: 58 + i * 22, text: line, size: 14, fill: [38, 42, 48, 255] }));
  return out;
}
