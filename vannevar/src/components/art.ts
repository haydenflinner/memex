// The figure number of each book page's drawing (PageArt). The home page
// holds Fig. 1 and one figure for each item of its fix list, so the book
// pages number on from there. A page not listed has no drawing.
import { page, type ProseCard } from '../lib/book';

const ORDER = ['eject', 'caps', 'harness', 'room', 'manifesto', 'shed', 'log'];
const fix = page('vannevar').cards.find((c): c is ProseCard => c.kind === 'prose' && c.site === 'fix');
const fixItems = (fix?.html.match(/<ul>([\s\S]*?)<\/ul>/)?.[1].match(/<li>/g) ?? []).length;
const first = 2 + fixItems;

export const FIGS: Record<string, number> = Object.fromEntries(ORDER.map((leaf, i) => [leaf, first + i]));
