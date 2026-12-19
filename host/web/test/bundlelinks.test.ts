// node test/bundlelinks.test.ts. The shipped bundle as a whole: every
// builder runs, every `[[link]]` a shipped page carries lands on a
// shipped page, every page folds into a shelf, and the front door and
// the games index list what they should. test/bundleharness.ts loads
// the bundle in node.
import { directives } from '../src/directives.ts';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { SHELVES, bookTree, leafOf, partsPage, rootOf, shelfListed, shelfPage } from '../src/shelves.ts';
import { recorder, server, web, type Card, type Text } from './bundleharness.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : `. ${detail}`}`);
    if (!ok) failed++;
};

const LINK = /\[\[([^\[\]|]+)(?:\|[^\[\]]*)?\]\]/g;
/// Code in a prose or markdown card (fenced blocks, inline spans) is
/// shown as code, so `[[int]]` there is a type, not a link.
const CODE = /```[\s\S]*?```|`[^`\n]*`/g;
/// Links a reader can follow: canvas texts, prose and markdown cards.
function linksOf(texts: Text[], cards: Pick<Card, 'kind' | 'text'>[]): string[] {
    const out: string[] = [];
    const prose = cards.filter((c) => c.kind === 'prose' || c.kind === 'markdown').map((c) => c.text.replace(CODE, ''));
    for (const src of [...texts.map((t) => t.content), ...prose])
        for (const m of src.matchAll(LINK)) out.push(m[1].trim());
    return out;
}
/// The first bare `[[x]]` text in the left margin, App.svelte's `bookClaim`.
function claimOf(texts: Text[]): string {
    return (
        [...texts]
            .filter((t) => t.x <= 120)
            .sort((a, b) => a.y - b.y || a.x - b.x)
            .map((t) => /^\[\[([^\[\]|]+)\]\]$/.exec(t.content.trim())?.[1])
            .find((n): n is string => !!n) ?? ''
    );
}

try {
    const { installDirectives } = await server.ssrLoadModule('/src/directives.ts');
    installDirectives(directives());
    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const games = await server.ssrLoadModule('/src/games.ts');
    const { readBakedPage } = await server.ssrLoadModule('/test/bakedpage.ts') as typeof import('./bakedpage.ts');
    const specs = bundle.bundleSpecs() as { name: string; url?: string; book?: string; build?: (d: unknown, ctx: unknown) => unknown }[];
    const names = specs.map((s) => s.name.toLowerCase());
    check('bundle: every name is unique', new Set(names).size === names.length);

    // Old bare names resolve by their tail, so a tail two pages share is
    // ambiguous. `piano` is both the music page and the sample bank.
    // Internal `features/*` chapters require their `features/` namespace
    // and do not claim legacy bare names.
    const tails = new Map<string, string[]>();
    for (const n of names) {
        if (n.startsWith('features/')) continue;
        tails.set(leafOf(n), [...(tails.get(leafOf(n)) ?? []), n]);
    }
    // The course's `*/hw1`, `*/hw2` and `*/hw3` submissions share a
    // tail on purpose: the gradebook reads every one.
    const SHARED_OK = new Set(['piano', 'hw1', 'hw2', 'hw3']);
    const shared = [...tails].filter(([t, ns]) => ns.length > 1 && !SHARED_OK.has(t));
    check('bundle: every bare name is one page (piano and the course aside)', !shared.length, shared.map(([t, ns]) => `${t}: ${ns.join(', ')}`).join('; '));
    // r[verify bundle.ns]
    check('bundle: every shipped page but welcome has a namespace', names.every((n) => n === 'welcome' || n.includes('/')), names.filter((n) => n !== 'welcome' && !n.includes('/')).join(', '));

    const pages = new Map<string, ReturnType<typeof readBakedPage>>();
    const built: string[] = [];
    for (const s of specs) {
        if (s.url) {
            const { texts, cards } = readBakedPage(readFileSync(join(web, s.url.split('?')[0])));
            // forgeBundlePage adds a baked leaf's claim when it lacks one
            if (s.book && !texts.some((t) => t.content === `[[${s.book}]]`)) texts.push({ content: `[[${s.book}]]`, x: 48, y: 24 });
            pages.set(s.name, { texts, cards });
            continue;
        }
        const r = recorder();
        try {
            await s.build!(r.d, { paperW: 1600 });
            built.push(s.name);
        } catch (e) {
            check(`build ${s.name}`, false, e instanceof Error ? e.stack ?? e.message : String(e));
        }
        pages.set(s.name, { texts: r.texts, cards: r.cards });
    }
    check('bundle: every builder ran', built.length === specs.filter((s) => !s.url).length, `${built.length} built`);

    // r[verify bundle.links]
    // Every link lands, by the resolver's local rules (nav.ts
    // `classifyName`): same namespace first, then the exact name, then a
    // bare name's tail. A `nina.family/x` link names the host's
    // published `x`. App pages (`atlas`, `toolbar`, `diff`) and URLs are
    // not shipped pages.
    // Text that can't be a page name (`[[$s == abc*]]`, a glob in the nu
    // book's operator table) opens nothing, and the std reference's
    // `[[T]]` heading is a type.
    const APP_PAGES = new Set(['atlas', 'toolbar', 'diff', 't']);
    const nameable = (l: string) => l.split('/').every((p) => /^[\p{L}\p{N}][\p{L}\p{N}._~'\- ]*$/u.test(p));
    const has = new Set(names);
    const land = (from: string, link: string): boolean => {
        const l = link.toLowerCase();
        if (/^[a-z][a-z0-9+.-]*:/.test(l) || l.startsWith('#') || l.includes('?') || APP_PAGES.has(l) || !nameable(l)) return true;
        if (l.startsWith('nina.family/')) return has.has(l.slice('nina.family/'.length));
        const ns = from.includes('/') ? from.split('/')[0] : '';
        if (!l.includes('/') && ns && has.has(`${ns}/${l}`)) return true;
        if (has.has(l)) return true;
        return !l.includes('/') && names.some((n) => n.endsWith(`/${l}`));
    };
    const dead: string[] = [];
    for (const [name, p] of pages) for (const l of linksOf(p.texts, p.cards)) if (!land(name, l)) dead.push(`${name} → [[${l}]]`);
    check('links: every shipped [[link]] lands on a shipped page', !dead.length, dead.join('; '));

    // r[verify shelf.fold]
    // The fold: every page sits in a shelf, two levels at most, and the
    // parts bin hangs off no shelf.
    const list = specs.map((s) => ({ id: s.name, name: s.name }));
    const claims: Record<string, string> = {};
    for (const [name, p] of pages) {
        const c = claimOf(p.texts);
        if (c) claims[name] = c;
    }
    const tree = bookTree(list, claims);
    const shelves = new Set(SHELVES.map((s) => shelfPage(s.id)));
    const roots = new Set(['welcome', ...shelves, 'parts/parts']);
    const stray = list.filter((p) => !roots.has(rootOf(tree, p.id))).map((p) => `${p.id} (claims ${claims[p.id] || 'nothing'})`);
    check('fold: every shipped page folds into welcome, a shelf, or the parts bin', !stray.length, stray.slice(0, 20).join('; '));
    const depth = (id: string) => {
        let k = 0;
        for (let at = tree.parent.get(id); at; at = tree.parent.get(at)) k++;
        return k;
    };
    const deep = list.filter((p) => depth(p.id) > 2).map((p) => p.id);
    check('fold: no page sits more than two levels under its shelf', !deep.length, deep.join(', '));
    check('fold: the shelves are the top rows', [...shelves].every((s) => !tree.parent.has(s) && (tree.children.get(s)?.length ?? 0) >= 2));
    // r[verify shelf.parts]
    check('fold: kits and banks sit in the parts bin', ['parts/game-kit', 'parts/img', 'parts/samples', 'parts/artbank', 'parts/palette'].every((n) => rootOf(tree, n) === 'parts/parts' && partsPage(n)));
    // r[verify shelf.dsa-split]
    check(
        'fold: nand2tetris is its own book, cad sits on draw and build, dsa keeps dsa-*',
        tree.parent.get('n2t/hack') === 'learn/n2t' &&
            tree.parent.get('make/cad') === 'shelf/make' &&
            (tree.children.get('learn/dsa') ?? []).every((n) => leafOf(n).startsWith('dsa-')),
        (tree.children.get('learn/dsa') ?? []).join(','),
    );

    // r[verify shelf.games-only]
    const gameNames = new Set(
        (games.GAMES as { name: string }[])
            .map((g) => g.name)
            .filter((n) => specs.some((s) => s.name === `games/${n}`))
            .map((n) => `games/${n}`),
    );
    const listed = linksOf(pages.get('play/games')!.texts, []).filter((l) => l !== 'shelf/play');
    check('games index: lists only games', listed.length > 10 && listed.every((l) => gameNames.has(l)), listed.filter((l) => !gameNames.has(l)).join(', '));
    // A family of pages that a gallery links shows on the index as its
    // gallery alone (shelfListed).
    const shown = [...gameNames].filter((g) => shelfListed(leafOf(g)));
    check('games index: lists every game', shown.every((g) => listed.includes(g)), shown.filter((g) => !listed.includes(g)).join(', '));

    // r[verify shelf.front-door]
    const door = linksOf(pages.get('welcome')!.texts, []);
    check(
        'front door: welcome links every shelf, through the host',
        SHELVES.every((s) => door.includes(`nina.family/${shelfPage(s.id)}`)),
        door.join(', '),
    );
    check('front door: welcome keeps the making-of-pong tape', pages.get('welcome')!.cards.some((c) => c.text.startsWith('// edittape — pong')));
    // r[verify shelf.layout]
    for (const sh of SHELVES) {
        const rows = linksOf(pages.get(shelfPage(sh.id))!.texts, []);
        check(`shelf ${sh.id}: lists its members`, rows.length >= 2 && rows.every((r) => tree.parent.get(r) === shelfPage(sh.id)), rows.join(', '));
    }

    // r[verify bundle.old-names]
    const by = (n: string) => bundle.bundleSpecByName(n)?.name;
    const manifest: ReadonlyMap<string, string> = bundle.shippedPageManifest();
    check('site manifest: every entry refers to a canonical shipped page',
        manifest.size > 0 && [...manifest.values()].every((name) => manifest.get(name.toLowerCase()) === name && by(name) === name));
    check('site manifest: canonical and legacy names resolve; unknown names do not',
        manifest.get('games/pong') === 'games/pong' && manifest.get('pong') === 'games/pong'
        && manifest.get('curriculum') === by('curriculum') && !manifest.has('missing-example'));
    check('site manifest: ambiguous leaf names require their namespace',
        manifest.get('music/piano') === 'music/piano' && !manifest.has('piano') && !manifest.has('hw1'));
    check('site manifest: features/* requires its namespace and does not shadow bare names',
        manifest.get('write-it-twice') === 'essays/write-it-twice' && manifest.get('features/write-it-twice') === 'features/write-it-twice');
    check('old names: `pong` finds games/pong', by('pong') === 'games/pong');
    check('old names: `game-kit` finds parts/game-kit', by('game-kit') === 'parts/game-kit');
    check('old names: a full name matches exactly', by('htc/htc-pictures') === 'htc/htc-pictures');
    check('old names: `curriculum` goes to the learn shelf', by('curriculum') === 'shelf/learn');
    check('old names: `welcome` stays bare', by('welcome') === 'welcome');
} finally {
    await server.close();
}

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
