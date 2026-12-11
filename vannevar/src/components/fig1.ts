// The parts of Fig. 1 and the rows they stand for: for each part, the
// strongest ledger row that honestly describes it. A part's words and
// stamp come from that claim, or for the page itself from a road of the
// eject page. A part whose row is gone drops its numeral and its line.
import { claim, table } from '../lib/book';

type Part = { n: number; key: string; road?: boolean; at: [number, number]; leader: string };

const PARTS: Part[] = [
  { n: 10, key: 'build', road: true, at: [178, 384], leader: 'M184 370 C 190 360, 196 352, 204 344' },
  { n: 12, key: 'ink', at: [88, 82], leader: 'M98 86 C 110 90, 118 98, 124 108' },
  { n: 14, key: 'pad', at: [32, 192], leader: 'M38 198 C 42 207, 46 211, 54 218' },
  { n: 16, key: 'touch', at: [32, 326], leader: 'M40 332 C 46 337, 52 341, 60 346' },
  { n: 18, key: 'keys', at: [540, 28], leader: 'M532 32 C 528 37, 524 40, 518 44' },
  { n: 20, key: 'tv', at: [548, 310], leader: 'M544 316 C 542 321, 540 325, 536 329' },
  { n: 22, key: 'body-track', at: [336, 480], leader: 'M348 472 C 357 468, 365 462, 378 451' },
  { n: 24, key: 'git', at: [400, 180], leader: 'M406 186 C 412 192, 416 196, 418 202' },
  { n: 26, key: 'eject-site', at: [534, 184], leader: 'M532 190 C 532 195, 530 199, 528 205' },
];

const roads = table('eject', 'roads').rows;

// the first sentence of a row's limit, which says where a part falls short
const firstSentence = (s?: string) => (s ?? '').trim().split(/(?<=[.!?])\s+/)[0] ?? '';

export const parts = PARTS.map((p) => {
  const r = p.road ? roads.find((x) => x.road === p.key) : claim(p.key);
  if (!r) return null;
  const href = p.road ? (r.key && claim(r.key) ? `/ledger#${r.key}` : '/eject') : `/ledger#${p.key}`;
  // a part that does not fully work prints where it stops, as the catalog does
  const limit = r.stamp !== 'works' ? firstSentence(r.limit) : '';
  return { ...p, text: p.road ? r.what : r.claim, stamp: r.stamp, href, limit };
}).filter((x): x is NonNullable<typeof x> => x !== null);
