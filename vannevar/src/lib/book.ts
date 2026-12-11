// The site's one data source: what `npm run eject` wrote from the Nina
// pages. Nothing in the site states a claim, a stamp or a count that is
// not in this file.
import raw from '../data/book.json';
import applinks from '../data/applinks.json';

export type Stamp = 'works' | 'partly' | 'bench' | 'absent';
export type Row = Record<string, string>;
export interface ProseCard { kind: 'prose'; html: string; site?: string }
export interface DataCard { kind: 'data'; name: string; cols: string[]; rows: Row[]; asks: string[] }
export interface CodeCard { kind: 'code'; text: string; checks: number }
export type Card = ProseCard | DataCard | CodeCard;
export interface Page {
  name: string;
  open: string;
  title: string;
  checks: { total: number; failed: string[]; compileError: string | null } | null;
  env: Record<string, string | number | boolean>;
  cards: Card[];
}

/** As We May Think, from the Nina edition's payload (eject.lina). */
export interface EssayPara { id: string; html: string }
export interface EssaySection { no: number; id: string; title: string; paras: EssayPara[] }
export interface Essay {
  source: { pdf: string; sha256: string; transcription: string };
  headnote: string[];
  sections: EssaySection[];
  errata: string[];
  words: number;
  /** does the deployed app ship the edition yet (src/data/deployed.json) */
  deployed: boolean;
}

/** LIFE, 10 September 1945: the condensed essay as LIFE set it (eject.lina,
 *  from host/web/aswe/life/). Boxes are in a 900-pixel copy of the scan. */
export type LifeBlock = { id: string; html: string; cont?: boolean } | { h: string[] } | { stars: true } | { turn: number };
export interface LifePicture { id: string; page: number; box: number[]; size: { w: number; h: number } | null }
export interface LifePlate extends LifePicture { by: string; alt: string; caption: { lead: string; text: string } | null }
export interface LifeAd extends LifePicture { side: 'left' | 'right'; name: string; copy: string }
export interface Life {
  source: { url: string; sha256: string; scan: string; issue: string; pages: number[] };
  title: { head: string; deck: string[]; byline: string; office: string; condensed: string };
  plates: LifePlate[];
  sidebar: { page: number; intro: string[]; head: string; items: { name: string; text: string }[] };
  ads: LifeAd[];
  pages: { page: number; blocks: LifeBlock[] }[];
  words: number;
}

/** A Modest Proposal, Swift's 1729 pamphlet, leaf by leaf from the Nina
 *  edition (eject.lina, from host/web/modest/). Folios are the logical
 *  pages of the source PDF; a paragraph keeps whole on its first leaf,
 *  `turn` links onward and `cont` marks a leaf that opens mid-paragraph. */
export interface ModestNote { id: string; mark: string; text: string }
export type ModestBlock = { movement: { no: string; title: string } } | { id: string; html: string; ornament?: boolean } | { turn: number };
export interface ModestLeaf { folio: number; leaf: number; cont?: number; blocks: ModestBlock[]; notes?: ModestNote[] }
export interface Modest {
  source: { pdf: string; sha256: string; transcription: string };
  title: { lines: string[] };
  description: string;
  /** provenance card, then colophon card, baked */
  front: string[];
  leaves: ModestLeaf[];
  errata: string;
  words: number;
  /** does the deployed app ship the edition yet (src/data/deployed.json) */
  deployed: boolean;
}

const book = raw as unknown as { ejected: string; app: string; pages: Record<string, Page>; essay?: Essay; life?: Life; modest?: Modest };

export const EJECTED = book.ejected;
export const APP = book.app;
export const pages = book.pages;
export const essay = book.essay;
export const life = book.life;
export const modest = book.modest;

export function page(leaf: string): Page {
  const p = book.pages[leaf];
  if (!p) throw new Error(`the book has no page "${leaf}": run npm run eject`);
  return p;
}

export function table(leaf: string, name: string): DataCard {
  const t = page(leaf).cards.find((c): c is DataCard => c.kind === 'data' && c.name === name);
  if (!t) throw new Error(`page "${leaf}" has no table "${name}"`);
  return t;
}

/** A prose card of the index page by its `// site: key` line. */
export function section(key: string): ProseCard {
  const c = page('vannevar').cards.find((x): x is ProseCard => x.kind === 'prose' && x.site === key);
  if (!c) throw new Error(`the index page has no "// site: ${key}" card`);
  return c;
}

/** A short line of the home page, from the index page's `copy` table. */
export function copy(slot: string): string {
  const r = table('vannevar', 'copy').rows.find((x) => x.slot === slot);
  if (!r) throw new Error(`the copy table has no slot "${slot}"`);
  return r.text;
}

export const claims = table('ledger', 'claims').rows;
export const areas = table('ledger', 'areas').rows;
export const claim = (key: string): Row | undefined => claims.find((c) => c.key === key);
export const tally = page('ledger').env as { total: number; works_n: number; partly_n: number; bench_n: number; absent_n: number };

export const STAMP_WORDS: Record<string, string> = {
  works: 'works today',
  partly: 'partly',
  bench: 'on the bench',
  absent: 'not built',
};

/** Where a `see` cell leads: the page in Vannevar Editor when a real
 *  browser opened it there (src/data/applinks.json, written by
 *  scripts/verify-app-links.lina), else the editor's front page. */
const OPENS = new Set<string>(((applinks as { app?: string; ok?: string[] }).app === APP ? (applinks as { ok?: string[] }).ok : []) ?? []);
/** Did a real browser open this page in the deployed editor? */
export const appOpens = (name: string): boolean => OPENS.has(name);

export function seeHref(name: string): string {
  // a tilde handle path, as the app's address bar shows it:
  // built-in pages (including vannevar/*) live under ~nina/.
  if (!appOpens(name)) return APP;
  const path = name.startsWith('nina/') ? `~${name}` : `~nina/${name}`;
  return `${APP}${path}`;
}

/** An h2 and its lead paragraphs, split so a section can style them apart. */
export function splitHeading(html: string): { heading: string; body: string } {
  const m = html.match(/^<h[23]>(.*?)<\/h[23]>/);
  return m ? { heading: m[1], body: html.slice(m[0].length) } : { heading: '', body: html };
}
