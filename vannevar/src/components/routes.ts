// Where each page of the book lives on this site, in the order of the
// sheet index in the footer. scripts/eject.lina holds the same map
// (ROUTES); a page the book does not hold is left out.
import { pages } from '../lib/book';
import { SITE } from './brand';

const ROUTES: [string, string][] = [
  ['vannevar', '/'],
  ['ledger', '/ledger'],
  ['log', '/log'],
  ['eject', '/eject'],
  ['caps', '/capabilities'],
  ['harness', '/harness'],
  ['room', '/room'],
  ['manifesto', '/manifesto'],
  ['aswethink', '/as-we-may-think'],
  ['shed', '/credits'],
];

// the home sheet carries the site's name; the book's own page title may still say the old one
export const sheets = ROUTES.filter(([leaf]) => pages[leaf]).map(([leaf, href], i) => ({ leaf, href, no: i + 1, title: href === '/' ? SITE : pages[leaf].title }));
