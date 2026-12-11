// What a page says about itself beyond its cards, from book.json: whether
// the live app has it, its description line, and the day it was pulled.
// eject.lina writes these; a field it has not written yet is undefined.
import { copy, type Page, type ProseCard } from '../lib/book';

export type PageX = Page & { deployed?: boolean; description?: string; pulled?: string };

/** A short copy-table line that may not exist yet: an empty string hides its slot. */
export const ui = (slot: string) => { try { return copy(slot); } catch { return ''; } };

/** Fills `{name}` holes in a copy line with values. */
export const fill = (text: string, vars: Record<string, string | number>) =>
  text.replace(/\{(\w+)\}/g, (m, k) => (k in vars ? String(vars[k]) : m));

/** True when the live app (APP in site.mjs) has this page today. */
export const deployed = (p: Page) => (p as PageX).deployed === true;

/** The day the page was pulled from Nina, if eject.lina recorded it. */
export const pulled = (p: Page) => (p as PageX).pulled ?? (typeof p.env?.pulled === 'string' ? (p.env.pulled as string) : undefined);

/** A page's description: its `// description:` line, else its first
 *  paragraph, cut at a sentence end when it runs long. */
export function describe(p: Page): string {
  const d = (p as PageX).description;
  if (d) return d;
  const lead = p.cards.find((c): c is ProseCard => c.kind === 'prose');
  const para = (lead?.html ?? '').match(/<p>([\s\S]*?)<\/p>/)?.[1] ?? '';
  const text = para.replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim();
  if (text.length <= 220) return text || p.title;
  const out: string[] = [];
  for (const s of text.split(/(?<=[.!?])\s+/)) {
    if (out.length && (out.join(' ') + ' ' + s).length > 220) break;
    out.push(s);
  }
  return out.join(' ');
}

/** An anchor id from a heading's text: lower case, words joined by dashes. */
export const slug = (html: string) =>
  html.replace(/<[^>]+>/g, '').replace(/&[#\w]+;/g, '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 60);

/** The section headings (Typst `==`) of a page's prose cards, in order,
 *  with the ids PageBody gives them. The page title is not one of them. */
export function headingsOf(p: Page): { id: string; html: string }[] {
  const out: { id: string; html: string }[] = [];
  for (const c of p.cards) {
    if (c.kind !== 'prose') continue;
    for (const m of c.html.matchAll(/<h3>([\s\S]*?)<\/h3>/g)) out.push({ id: slug(m[1]), html: m[1] });
  }
  return out;
}
