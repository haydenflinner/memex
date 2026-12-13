import { cpSync, existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'astro/config';
import sitemap from '@astrojs/sitemap';
import { SITE, ESSAY_TEXT, PREVIEW_SLUG } from './site.mjs';

// The LIFE scans (life-art/, cut by scripts/life-art.mjs) are LIFE's
// pictures, under copyright. They go into dist/life/ only when
// ESSAY_TEXT in site.mjs is 'full', so an 'excerpts' build ships none.
const lifeArt = {
  name: 'life-art',
  hooks: {
    'astro:build:done': ({ dir }) => {
      const from = fileURLToPath(new URL('./life-art', import.meta.url));
      const keep = { recursive: true, filter: (f) => !f.endsWith('.json') };
      if (ESSAY_TEXT === 'full' && existsSync(from)) cpSync(from, fileURLToPath(new URL('./life/', dir)), keep);
      // the unlisted preview for LIFE's permission desk (site.mjs PREVIEW_SLUG)
      else if (PREVIEW_SLUG && existsSync(from)) cpSync(from, fileURLToPath(new URL(`./preview/${PREVIEW_SLUG}/life/`, dir)), keep);
    },
  },
};

// The words of every page date from the last eject (src/data/book.json).
const { ejected } = JSON.parse(readFileSync(new URL('./src/data/book.json', import.meta.url), 'utf8'));

// `format: 'file'` emits real *.html files. Cloudflare assets 307
// `/x.html` to `/x`, so every internal link is extensionless, and so is
// every address in the sitemap. `site` feeds the canonical and Open
// Graph addresses in src/components/Head.astro.
export default defineConfig({
  site: SITE,
  integrations: [
    lifeArt,
    sitemap({
      filter: (page) => !page.includes('/404') && !page.includes('/preview/'),
      lastmod: new Date(ejected),
      namespaces: { news: false, xhtml: false, image: false, video: false },
    }),
  ],
  build: { format: 'file', inlineStylesheets: 'always' },
  // Keep bundled JavaScript external. Only the theme bootstrap has a CSP hash.
  // Preserve Vite's default limit for other assets (fonts, CSS, images).
  vite: { build: { assetsInlineLimit: (filePath) => filePath.endsWith('.js') ? false : undefined } },
  // dev only: a proxied preview (Orca, a tunnel) marks subresource
  // fetches cross-site and the dev server refuses them
  security: { checkOrigin: false },
});
