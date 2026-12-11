// The site's name, in one place. The wordmark in the nav and the footer,
// the page titles, Open Graph and JSON-LD read it from here, and
// scripts/og.lina reads WORD and TLD from this file for the share cards.
// public/site.webmanifest is plain JSON, so it spells the name itself.
export const WORD = 'vannevar';
export const TLD = '.tech';
export const SITE = `${WORD}${TLD}`;
