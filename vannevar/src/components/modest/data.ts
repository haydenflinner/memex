// A Modest Proposal from book.json (eject.lina). Nothing here writes a
// word of its own: the title lines, the provenance and colophon, the
// errata and every leaf's text and notes come from the Nina edition.
import { APP, modest } from '../../lib/book';
import { L } from '../aswe/data';

export { modest, L };
/** Does the live app ship the edition? Only then do editor links show. */
export const live = modest?.deployed === true;
export const editorHref = `${APP}#/reference/a-modest-proposal`;
