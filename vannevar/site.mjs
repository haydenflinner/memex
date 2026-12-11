// The two addresses this site names, in one place.
//
// SITE is where this static site is served. APP is where the Nina app
// answers. The app lives under app.vannevar.tech: at
// first a second name on the same server
// (docs/proposals/app-on-vannevar-tech.md has the steps, written for
// another name). The two cannot share one host: the app uses the root
// path for its own page addresses.
//
// scripts/eject.lina copies APP into src/data/book.json, so every app
// link on the site follows it. astro.config.mjs, scripts/linkcheck.mjs,
// scripts/pagecheck.mjs and scripts/deployed.mjs read these too. After a
// change here: `npm run eject`, `npm run build`, `npm run linkcheck`.
export const SITE = 'https://vannevar.tech';
export const APP = 'https://app.vannevar.tech/';

// How much of As We May Think the /as-we-may-think page prints.
//
//   'full'      LIFE's pages of 10 September 1945 set again, with
//               Crimi's drawings and the advertisements cut from the
//               scan (life-art/ goes into dist/life/), and the whole
//               Atlantic essay at /as-we-may-think/atlantic
//   'excerpts'  the guide, short quoted passages with our comments, the
//               notes, and links to The Atlantic's free copy and to the
//               LIFE issue on Google Books; no scan and no full text
//
// Both printings are under US copyright until the end of 2040: The
// Atlantic Monthly Company renewed the July 1945 issue on 4 January 1973
// (R542464), and Time Inc. renewed LIFE of 10 September 1945 on 30 March
// 1973 (R549128). docs/devlog/aswe-page-2026-12-04.md has the records.
// So the default ships nothing copyrighted. Change this one word to
// switch; then `npm run build`.
// ESSAY_TEXT=full in the environment builds the other way for a check.
// The full LIFE edition at an unlisted address, for LIFE's permission
// desk to see what we ask to publish: /preview/<PREVIEW_SLUG>. It is not
// linked from any page, it is out of the sitemap, and the page and its
// headers say noindex. Anyone with the link can still read it, so treat
// the link as private and rotate the slug (or set it to '') once LIFE has
// answered. Empty: no preview page is built.
export const PREVIEW_SLUG = 'life-kmwl51uaksqj';

export const ESSAY_TEXT = (typeof process !== 'undefined' && process.env?.ESSAY_TEXT) || 'excerpts';
