import { LoroDoc, LoroMap, LoroText } from '../../../loro/loro-js/src/index.ts';
import type { Card, Text } from './bundleharness.ts';

const magic = (bytes: Buffer, at = 0) => bytes.toString('ascii', at, at + 4) === 'loro';

function frames(bytes: Buffer): Buffer[] {
    if (magic(bytes)) return [bytes];
    const parts: Buffer[] = [];
    for (let at = 0; at < bytes.length;) {
        if (at + 4 > bytes.length) throw new Error('short Loro frame header');
        const body = at + 4;
        at = body + bytes.readUInt32LE(at);
        if (at > bytes.length || at - body < 4 || !magic(bytes, body)) throw new Error('invalid Loro frame');
        parts.push(bytes.subarray(body, at));
    }
    if (!parts.length) throw new Error('empty Loro page');
    return parts;
}

// The link check needs only the canvas text and the card kind and text.
// Read those fields from the same snapshots the browser ships.
export function readBakedPage(bytes: Buffer): { texts: Text[]; cards: Pick<Card, 'kind' | 'text'>[] } {
    const doc = new LoroDoc();
    for (const part of frames(bytes)) doc.import(part);
    const kind = doc.getMap('meta').get('kind');
    if (kind !== 'literate.page' && kind !== 'paper' && kind !== 'kit') throw new Error(`not a literate page (kind=${kind})`);

    const number = (value: unknown) => typeof value === 'number' ? value : 0;
    const canvas = doc.getMap('texts');
    const texts = canvas.keys().sort().flatMap((id) => {
        const entry = canvas.get(id);
        if (!(entry instanceof LoroMap)) return [];
        const content = entry.get('content');
        return [{ content: typeof content === 'string' ? content : '', x: number(entry.get('x')), y: number(entry.get('y')) }];
    });
    const cards = doc.getMap('cards');
    const legacy = doc.getMap('cells');
    const entries = [...cards.values(), ...legacy.keys().filter((id) => cards.get(id) === undefined).map((id) => legacy.get(id))];
    return { texts, cards: entries.flatMap((entry) => {
        if (!(entry instanceof LoroMap)) return [];
        const text = entry.get('text');
        const kind = entry.get('kind');
        return text instanceof LoroText ? [{ kind: typeof kind === 'string' ? kind : 'code', text: text.toString() }] : [];
    }) };
}
