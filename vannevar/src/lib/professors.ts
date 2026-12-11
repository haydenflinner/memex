// Authored cards for this standalone guide, not a pulled Nina book. Keep
// them outside pages/: that directory's env.json records real app pulls.
// No computed stamps, check results, or compiler output are fabricated.
import copySource from '../../professors/00-data-copy.txt?raw';
import stopsSource from '../../professors/01-data-stops.txt?raw';
import starter from '../../professors/02-code-starter.txt?raw';

export interface Stop {
    id: string; label: string; title: string; intro: string;
    prompt: string; action: string; expect: string; note: string;
    page: string; link: string; visual: string;
}

// The data-card contract, same shape as scripts/eject.lina's bake_data:
// a name line, a header line, the rows. Tabs when the card has them,
// else commas with CSV quoting. Rows below a blank line are asks, not
// data.
const splitRow = (line: string, delim: string) => {
    const cells: string[] = [];
    let cur = '';
    let q = false;
    for (let i = 0; i < line.length; i++) {
        const c = line[i];
        if (q) {
            if (c === '"') {
                if (line[i + 1] === '"') { cur += '"'; i++; }
                else q = false;
            } else cur += c;
        } else if (c === '"') q = true;
        else if (c === delim) { cells.push(cur.trim()); cur = ''; }
        else cur += c;
    }
    cells.push(cur.trim());
    return cells;
};

const parseData = (text: string) => {
    const lines = text.replace(/\r\n?/g, '\n').split('\n');
    let end = lines.length;
    for (let i = 1; i < lines.length; i++) {
        if (!lines[i].trim()) { end = i; break; }
    }
    const sect = lines.slice(0, end);
    const delim = sect.some((l) => l.includes('\t')) ? '\t' : ',';
    const cols = splitRow(sect[1] ?? '', delim);
    const bad: string[] = [];
    const rows = sect.slice(2).filter((l) => l.trim()).map((l) => {
        const cells = splitRow(l, delim);
        if (cells.length !== cols.length) bad.push(`row "${cells[0]}" has ${cells.length} cells for ${cols.length} columns`);
        return Object.fromEntries(cols.map((c, i) => [c, cells[i] ?? '']));
    });
    return { name: (sect[0] ?? '').trim(), rows, bad };
};

const cards = [parseData(copySource), parseData(stopsSource)];
const data = (name: string) => {
    const card = cards.find((c) => c.name === name);
    if (!card || card.bad.length) throw new Error(`Invalid professor walkthrough table: ${name}`);
    return card.rows;
};
export const copy: Record<string, string> = Object.fromEntries(data('copy').map((r) => [r.key, r.text]));
export const stops: Stop[] = data('stops') as unknown as Stop[];
export { starter };
