// The source the app would compile for a `.memex` chapter: code cells
// concat, `use "…"` includes resolve from the kit dirs, and `data`/
// `chart`/`widget` cells lower to generated Mimas (datakit/widgetkit).
// Shared by page-render and the env tests.
import { readFileSync, existsSync } from 'node:fs';
import { dirname, isAbsolute, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseChapter, type ChapterCell } from '../src/chapter.ts';
import { gatherImports, importTarget } from '../src/includes.ts';
import type { Forger } from './bundleforge.ts';
import { assembleSource } from '../src/assemble.ts';

export const web = join(dirname(fileURLToPath(import.meta.url)), '..');

/// Return only this file. The outer splice owns the dependency graph.
export function litResolver(extraDirs: string[] = []) {
    const dirs = [...extraDirs, 'lessons', 'lessons/env', 'games', 'memex', 'story', 'mel'].map((d) =>
        isAbsolute(d) ? d : join(web, d),
    );
    return (name: string): string | null => {
        const target = importTarget(name);
        for (const dir of dirs) {
            for (const file of target.files) {
                const path = join(dir, file);
                if (!existsSync(path)) continue;
                const text = readFileSync(path, 'utf8');
                if (file.endsWith('.lina')) return text;
                const cells = parseChapter(text);
                const own = ownSource(cells);
                if (target.page) return own;
                return assembleSource(cells, own, () => null).src;
            }
        }
        return null;
    };
}

/// Warm the asynchronous store once with the same queue as the live page.
export async function warmedResolver(extraDirs: string[], seed: string, forger: Forger): Promise<(name: string) => string | null> {
    const loose = litResolver(extraDirs);
    const pages = await gatherImports(seed, async name => loose(name) ?? forger.resolve(importTarget(name).stem));
    return name => pages[name.toLowerCase()] ?? loose(name);
}

/** The code cells' concat — a chapter's own program before generated
 *  parts attach. */
export const ownSource = (cells: ChapterCell[]) =>
    cells.filter((c) => c.kind === 'code').map((c) => c.text).join('\n\n');

// `extra` is code the caller adds after the page's own cards, as a card at
// the end would be. It sees what the page sees, also the lets of a used
// page that it reads.
export function pageSource(litPath: string, extra = ''): string {
    const cells = parseChapter(readFileSync(litPath, 'utf8'));
    // siblings resolve before the kit dirs, a chapter's `use "x"` most
    // likely means the `.memex`/`.lina` sitting next to it
    const own = extra ? `${ownSource(cells)}\n\n${extra}` : ownSource(cells);
    return assembleSource(cells, own, litResolver([dirname(litPath)])).src;
}
