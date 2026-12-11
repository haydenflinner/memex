// Every prose card of the .memex chapters (lessons/, papers/) as JSONL for
// host/typeset/examples/corpus_probe.rs: {"id", "markup", "w"}.
//   cd host/web && node ../../tools/typst-qa/collect-lit.mts > /tmp/lit.jsonl
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
const web = process.cwd();
const { parseChapter } = await import(join(web, 'src/chapter.ts'));
const walk = (d: string): string[] =>
    readdirSync(d).flatMap((f) => {
        const p = join(d, f);
        return statSync(p).isDirectory() ? walk(p) : [p];
    });
for (const f of [...walk(join(web, 'lessons')), ...walk(join(web, 'papers'))].filter((f) => f.endsWith('.memex'))) {
    parseChapter(readFileSync(f, 'utf8')).forEach((c: any, i: number) => {
        if (c.kind === 'prose' && c.text.trim())
            console.log(JSON.stringify({ id: `lit:${relative(web, f)}#${i}`, markup: c.text, w: 660 }));
    });
}
