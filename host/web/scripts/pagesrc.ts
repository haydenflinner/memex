// The source the app would compile for a `.memex` chapter: code cells
// concat, `use "…"` includes resolve from the kit dirs, and `data`/
// `chart`/`widget` cells lower to generated Mimas (datakit/widgetkit).
// Shared by page-render and the env tests.
import { readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseChapter, type ChapterCell } from '../src/chapter.ts';
import { includeNames } from '../src/includes.ts';
import type { Forger } from './bundleforge.ts';
import { assembleSource } from '../src/assemble.ts';
import { stripModuleChecks } from '../src/directives.ts';

export const web = join(dirname(fileURLToPath(import.meta.url)), '..');

/// `use "name"` resolution for the headless scripts: the kit dirs hold
/// `.lina` sources; a `.memex` chapter resolves to ITS assembled source
/// (recursively, its own widgets/data/includes ride along).
export function litResolver(extraDirs: string[] = []) {
    const dirs = [...extraDirs, 'lessons', 'lessons/env', 'games', 'story', 'mel'].map((d) =>
        d.startsWith('/') ? d : join(web, d),
    );
    const inflight = new Set<string>();
    const chapterSource = (lit: string): string | null => {
        // a self-include would recurse forever, the outer
        // assemble's `seen` only dedups at queue level
        if (inflight.has(lit)) return null;
        inflight.add(lit);
        try {
            const cells = parseChapter(readFileSync(lit, 'utf8'));
            const own = ownSource(cells);
            return assembleSource(cells, own, resolve).src;
        } finally {
            inflight.delete(lit);
        }
    };
    const resolve = (name: string): string | null => {
        // `use "page:<name>"` / `use "<name>.memex"` import a page as a
        // module: the same resolution as a bare `use`, then the page's own
        // top-level checks drop out — they are the page's tests, not
        // exports. Mirrors `lina`'s `use "page:<name>"` (MEMEX_PAGES_DIR +
        // lessons dirs) and the browser's `fetchPageSource`.
        const moduleImport = name.startsWith('page:') || name.endsWith('.memex');
        const want = moduleImport ? name.replace(/^page:/, '').replace(/\.memex$/, '') : name;
        for (const dir of dirs) {
            for (const ext of ['.lina', '.lina', '.lina']) {
                const p = join(dir, `${want}${ext}`);
                if (existsSync(p)) {
                    const src = readFileSync(p, 'utf8');
                    return moduleImport ? stripModuleChecks(src) : src;
                }
            }
            const memex = join(dir, `${want}.memex`);
            const lit = existsSync(memex) ? memex : join(dir, `${want}.memex`);
            if (existsSync(lit)) {
                const src = chapterSource(lit);
                if (src == null) return null;
                return moduleImport ? stripModuleChecks(src) : src;
            }
        }
        return null;
    };
    return resolve;
}

/// A sync resolver for `assembleSource` whose bundle-forged includes
/// are already warm. `assembleSource`'s walk is synchronous and forging
/// a page is not (vite boot, spec build), so the reachable graph is
/// pre-walked here: every `use`/`embed` name loose resolution answers
/// is left to it (loose stays ahead, exactly today's order), and each
/// miss is offered to the forger — a hit's own includes queue too, so
/// forged-of-forged chains resolve in one pass. The forger boots vite
/// only when a name actually reaches it.
export async function warmedResolver(extraDirs: string[], seed: string, forger: Forger): Promise<(name: string) => string | null> {
    const loose = litResolver(extraDirs);
    const forged = new Map<string, string | null>();
    const seen = new Set<string>();
    const queue = [...includeNames(seed)];
    while (queue.length) {
        const name = queue.shift()!;
        const key = name.toLowerCase();
        if (!key || seen.has(key)) continue;
        seen.add(key);
        if (loose(name) != null) continue;
        const src = await forger.resolve(name);
        forged.set(key, src);
        if (src != null) queue.push(...includeNames(src));
    }
    return (name) => loose(name) ?? forged.get(name.toLowerCase()) ?? null;
}

/** The code cells' concat — a chapter's own program before generated
 *  parts attach. */
export const ownSource = (cells: ChapterCell[]) =>
    cells.filter((c) => c.kind === 'code').map((c) => c.text).join('\n\n');

export function pageSource(litPath: string): string {
    const cells = parseChapter(readFileSync(litPath, 'utf8'));
    // siblings resolve before the kit dirs, a chapter's `use "x"` most
    // likely means the `.memex`/`.lina` sitting next to it
    return assembleSource(cells, ownSource(cells), litResolver([dirname(litPath)])).src;
}
