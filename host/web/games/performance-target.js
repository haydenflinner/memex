// performance-target
import { redraw } from 'lit';

let hits = 0;
let last = 'never';

export function click(x, y) {
  hits++;
  last = 'x ' + Math.round(x * 100) + '% · y ' + Math.round(y * 100) + '%';
  redraw();
}

export function reset() {
  hits = 0;
  last = 'reset';
  redraw();
  return hits;
}

export function count() { return hits; }

export function view() {
  return [
    { kind: 'rect', x: 0, y: 0, w: 300, h: 120, fill: [23, 31, 45, 255], rx: 10 },
    { kind: 'text', x: 16, y: 30, text: 'performance target', size: 16, fill: [226, 232, 240, 255] },
    { kind: 'text', x: 16, y: 62, text: 'hits ' + hits, size: 26, fill: [52, 211, 153, 255] },
    { kind: 'text', x: 16, y: 92, text: last, size: 13, fill: [148, 163, 184, 255] },
  ];
}
