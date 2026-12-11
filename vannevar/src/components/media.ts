// Pictures and films of real Nina pages, from the media and video lanes'
// manifests. Either file may be missing: a glob that matches nothing
// gives an empty list, and every slot that would show one renders
// nothing instead.
import type { Row } from '../lib/book';

export interface Shot { slug: string; file: string; avif?: string; page: string; keys: string[]; area: string; alt: string; w: number; h: number; theme?: string; clip?: unknown; deployed?: boolean }

/** True only when the manifest says the live app has the shot's page. A
 *  shot with no `deployed` field gets no link: the site does not guess. */
export const inApp = (s?: Shot) => s?.deployed === true;
export interface Video {
  slug: string; role: 'demo' | 'loop'; mp4?: string; webm?: string; poster?: string; captions?: string; transcript?: string;
  w: number; h: number; seconds?: number; title: string; alt: string; keys?: string[];
}

const firstJson = (m: Record<string, unknown>): unknown[] => {
  const mod = Object.values(m)[0] as { default?: unknown } | undefined;
  const v = mod?.default ?? mod;
  return Array.isArray(v) ? v : [];
};

export const shots = firstJson(import.meta.glob('../data/shots.json', { eager: true })) as Shot[];
export const videos = firstJson(import.meta.glob('../data/videos.json', { eager: true })) as Video[];

/** A manifest path as a site URL: `x.webp`, `shots/x.webp` and `/shots/x.webp` all work. */
export const url = (dir: string, file?: string) => {
  if (!file) return undefined;
  if (/^(https?:)?\//.test(file)) return file;
  return file.startsWith(`${dir}/`) ? `/${file}` : `/${dir}/${file}`;
};

const hits = (keys: string[] | undefined, want: string[]) => (keys ?? []).some((k) => want.includes(k));

// one page's pair (light and dark) when the manifest has both, else the first
const pairOf = (found: Shot[]): Shot[] => {
  if (!found.length) return [];
  const first = found[0];
  const pair = found.filter((s) => s.page === first.page && s.slug !== first.slug && s.theme && s.theme !== first.theme);
  return pair.length ? [first, pair[0]] : [first];
};
const isHero = (s: Shot) => /^hero/.test(s.slug);

/** The shots for an area or for any of these ledger keys, leaving out the
 *  slugs in `exclude`. The hero shots stay out: they have their own slot. */
export function shotsFor(opts: { area?: string; keys?: string[]; exclude?: Set<string> }): Shot[] {
  const want = opts.keys ?? [];
  const skip = opts.exclude ?? new Set<string>();
  return pairOf(shots.filter((s) => !isHero(s) && !skip.has(s.slug) && ((opts.area && s.area === opts.area) || hits(s.keys, want))));
}

/** The slugs the area cards show, so a section further down the same page can pick another picture. */
export const cardShotSlugs = (areaSlugs: string[]) => new Set(areaSlugs.flatMap((a) => shotsFor({ area: a }).map((s) => s.slug)));

/** The picture for the slot under the hero, when there is no demo film. */
export const heroShots = pairOf([...shots.filter((s) => s.slug === 'hero'), ...shots.filter((s) => isHero(s) && s.slug !== 'hero')]);

export const demo = videos.find((v) => v.role === 'demo');
/** The short loops: the first plays in the hero, beside the call to open
 *  Nina, and the rest stand in the strip under the demo film. */
export const loops = videos.filter((v) => v.role === 'loop');
export const heroLoop = loops[0];
export const stripLoops = loops.slice(1);

export function loopFor(opts: { area?: string; keys?: string[]; rows?: Row[] }): Video | undefined {
  const want = [...(opts.keys ?? []), ...(opts.rows ?? []).map((r) => r.key)];
  return videos.find((v) => v.role === 'loop' && hits(v.keys, want));
}
