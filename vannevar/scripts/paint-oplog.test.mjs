// node --test vannevar/scripts/paint-oplog.test.mjs
// The Vannevar Paint op log: order, merge, undo, replay and convergence.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { OpLog, render, fnv, shuffleTest, hiddenSet, opId, W } from '../public/paint/oplog.js';

const line = (x0, y0, x1, y1, color = '#000000', tool = 'brush', size = 3) => ({
  tool, color, size, pts: [x0, y0, 0, x1, y1, 16],
});

test('apply is idempotent and keeps one total order', () => {
  const a = new OpLog('a');
  const op = a.local('stroke', line(10, 10, 50, 50));
  assert.equal(a.apply(op), -1);
  assert.equal(a.length, 1);
});

test('two painters converge whatever the delivery order', () => {
  const a = new OpLog('a');
  const b = new OpLog('b');
  // concurrent: neither has seen the other
  const a1 = a.local('stroke', line(0, 100, 400, 100, '#ff0000'));
  const b1 = b.local('stroke', line(200, 0, 200, 300, '#0000ff'));
  const a2 = a.local('fill', { color: '#00ff00', x: 5, y: 5 });
  // b receives a's ops late, a receives b's op between its own
  for (const op of [a1, a2]) b.apply(op);
  a.apply(b1);
  assert.equal(a.digest(), b.digest());
  assert.equal(fnv(render(a.sorted)), fnv(render(b.sorted)));
});

test('fill and eraser do not commute, the agreed order does', () => {
  const ops = [
    { kind: 'stroke', peer: 'a', n: 1, lam: 1, ...line(0, 50, W - 1, 50) },
    { kind: 'fill', peer: 'b', n: 1, lam: 2, color: '#ff0000', x: 5, y: 5 },
    { kind: 'stroke', peer: 'a', n: 2, lam: 2, tool: 'eraser', color: '#000000', size: 4, pts: [100, 50, 0] },
  ];
  // drawn in the two possible orders of the concurrent pair, the pixels differ
  const fillFirst = new Uint8ClampedArray(render([ops[0], ops[1], ops[2]]));
  const eraseFirst = new Uint8ClampedArray(render([ops[0], ops[2], ops[1]]));
  assert.notEqual(fnv(fillFirst), fnv(eraseFirst));
  // but every delivery order gives the same log order, so the same pixels
  const log = new OpLog('x');
  for (const op of ops) log.apply(op);
  const r = shuffleTest(ops, render(log.sorted), 24);
  assert.equal(r.same, r.trials);
});

test('undo is an operation: the past still shows the stroke', () => {
  const a = new OpLog('a');
  const s = a.local('stroke', line(10, 10, 90, 10));
  const empty = fnv(render([]));
  const drawn = fnv(render(a.sorted));
  a.local('undo', { target: opId(s) });
  assert.equal(fnv(render(a.sorted)), empty, 'after the undo the canvas is empty');
  assert.equal(fnv(render(a.sorted, 1)), drawn, 'scrubbed to before the undo, the stroke shows');
  a.local('redo', { target: opId(s) });
  assert.equal(fnv(render(a.sorted)), drawn);
  assert.equal(hiddenSet(a.sorted).size, 0);
});

test('missing() sends exactly what a peer lacks', () => {
  const a = new OpLog('a');
  const b = new OpLog('b');
  a.local('stroke', line(1, 1, 2, 2));
  a.local('stroke', line(3, 3, 4, 4));
  b.apply(a.sorted[0]);
  const need = a.missing(b.versionVector());
  assert.deepEqual(need.map(opId), ['a:2']);
});

test('the log is small next to its pixels', () => {
  const a = new OpLog('a');
  for (let i = 0; i < 100; i++) {
    const pts = [];
    for (let k = 0; k < 40; k++) pts.push(100 + k * 5, 100 + i * 4 + (k % 3), k * 16);
    a.local('stroke', { tool: 'brush', color: '#123456', size: 2, pts });
  }
  const logBytes = JSON.stringify(a).length;
  const rawBytes = render(a.sorted).length;
  assert.ok(logBytes * 10 < rawBytes, `log ${logBytes} B vs raw ${rawBytes} B`);
});
