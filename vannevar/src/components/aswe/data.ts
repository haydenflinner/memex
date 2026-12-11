// The words and tables of the `aswethink` page, the essay from the Nina
// edition and LIFE's pages, for the /as-we-may-think pages and their
// parts. Nothing here writes a word of its own: every label is a row of
// the page's `lines` table.
import { APP, essay, life, page, splitHeading, claim, type DataCard, type ProseCard, type Row } from '../../lib/book';
import { smart } from '../typo';
import { ESSAY_TEXT, PREVIEW_SLUG } from '../../../site.mjs';

export const pg = page('aswethink') as ReturnType<typeof page> & { description?: string };
export const full = ESSAY_TEXT === 'full';
/// Where LIFE's scans are served: /life in a 'full' build, else under the
/// unlisted preview (astro.config.mjs copies them to the same place).
export const lifeBase = full ? '/life' : `/preview/${PREVIEW_SLUG}/life`;
export { essay, life };

export const table = (name: string): Row[] => {
  const t = pg.cards.find((c): c is DataCard => c.kind === 'data' && c.name === name);
  if (!t) throw new Error(`page aswethink has no table "${name}"`);
  return t.rows;
};
const lines = Object.fromEntries(table('lines').map((r) => [r.slot, r.line]));
/** A short line of the page, typeset; an empty string when the table lacks it. */
export const L = (slot: string) => smart(lines[slot] ?? '');

const prose = pg.cards.filter((c): c is ProseCard => c.kind === 'prose');
export const lede = splitHeading(prose.find((c) => !c.site)?.html ?? '');
/** A prose card by its `// site: key` line, split into heading and body. */
export const card = (key: string) => {
  const c = prose.find((x) => x.site === key);
  return c ? splitHeading(c.html) : { heading: '', body: '' };
};

export type Note = Row & { para?: string; life?: string };
export const notes = table('notes') as Note[];
export const adNotes = new Map(table('ads').map((r) => [r.ad, r]));
/** A LIFE subhead's first line to the trail page it opens (the `heads` table). */
export const heads = new Map(table('heads').map((r) => [r.head, r.opens]));
/** The "what came true" note of a trail page. */
export const noteOf = (trail: string) => notes.find((n) => n.trail === trail);

/** A source's short name: a Wikipedia article's title, else the host. */
export const srcName = (u: string) => {
  const url = new URL(u);
  if (url.hostname.endsWith('wikipedia.org')) return `${decodeURIComponent(url.pathname.split('/').pop() ?? '').replace(/_/g, ' ')} (Wikipedia)`;
  return url.hostname.replace(/^www\./, '');
};

/** The `originals` table: where to read each printing, grouped by printing in table order (LIFE first). */
export const originals = table('originals').reduce<{ printing: string; links: { link: string; href: string }[] }[]>((acc, r) => {
  const g = acc.find((x) => x.printing === r.printing) ?? acc[acc.push({ printing: r.printing, links: [] }) - 1];
  g.links.push({ link: r.link, href: r.href });
  return acc;
}, []);

export const edRow = claim('aswethink');
/** Does the live app ship the edition? Only then do editor links show. */
export const live = essay?.deployed === true;
export const editorHref = (leaf: string) => `${APP}#/reference/${leaf}`;
export const ATLANTIC = 'https://www.theatlantic.com/magazine/archive/1945/07/as-we-may-think/303881/';
export const GBOOKS = 'https://books.google.com/books?id=uUkEAAAAMBAJ';
