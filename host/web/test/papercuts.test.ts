import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { assembleSource } from '../src/assemble.ts';
import { parseChapter } from '../src/chapter.ts';
import { withEnv } from '../src/liveenv.ts';
import { flowProseWrap } from '../src/phoneflow.ts';
import { ownSource, pageSource, web } from '../scripts/pagesrc.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
const fixture = join(web, 'lessons/devlog-papercuts.memex');
const src = pageSource(fixture);
const page = new PageHandle();
const checks = JSON.parse(page.runChecksSource(src));
assert.ok(!checks.compileError, checks.compileError);
assert.equal(checks.results.length, 6);
assert.deepEqual(checks.results.filter((check: { ok: boolean }) => !check.ok), []);
const live = JSON.parse(page.liveDrawsSource(src, undefined, undefined, true));
assert.ok(!live.compileError, live.compileError);
const report = live.env.papercut_rankings;
assert.match(report.rows[0][4], /^108(?:\.0)?$/);
assert.deepEqual(report.rows, [
    ['env.typst-spec-killed', '2', '2 (2/2)', '113.6', report.rows[0][4], '0', '1/2'],
    // two events since wasm-missing-cmake-clang (2026-12-07), three occurrences
    ['env.missing-local-build-deps', '2', '3 (2/2)', '-', '-', '2', '0/2'],
    ['mimas.leading-infix', '1', '- (0/1)', '-', '-', '1', '0/1'],
    ['mimas.rows-ambiguous-struct', '1', '1 (1/1)', '-', '-', '1', '0/1'],
    ['mimas.vm-contains-null-panic', '1', '1 (1/1)', '-', '-', '1', '0/1'],
]);
assert.equal(report.footer, '6/7 events lack measured time; 0 malformed rows skipped.');
const cards = parseChapter(readFileSync(fixture, 'utf8'));
const reportCard = cards.find((card) => card.kind === 'prose' && card.text.startsWith('== Report'));
assert.ok(reportCard);
const rendered = JSON.parse(page.typesetSvg(withEnv(reportCard.text, live.env), 820));
assert.ok(rendered.svg, rendered.error);
for (const width of [520, 400]) {
    const compact = JSON.parse(page.typesetSvg(withEnv(reportCard.text, live.env), width));
    assert.ok(compact.svg, compact.error);
    assert.ok(compact.h < rendered.h * 1.8, `Expected a table at ${width}pt: wide=${rendered.h}, compact=${compact.h}`);
    const columnEdges = [...compact.svg.matchAll(/transform="translate\(([\d.]+) [\d.]+\)" d="M 0 0v [\d.]+"/g)]
        .map((match) => Number(match[1]));
    assert.equal(columnEdges.length, 8, `Expected seven table columns at ${width}pt`);
    assert.ok(columnEdges[1] - columnEdges[0] >= 80,
        `Expected room for Cause at ${width}pt: column edges=${columnEdges}`);
}
const phone = JSON.parse(page.typesetSvg(withEnv(reportCard.text, live.env), flowProseWrap(320 - 32)));
assert.ok(phone.svg, phone.error);
assert.ok(phone.h > rendered.h * 2.5, `Expected stacked rows at phone width: desktop=${rendered.h}, phone=${phone.h}`);
console.log(report.rows.map((row: string[]) => row.join('\t')).join('\n'));
console.log(report.footer);

const cells = parseChapter(readFileSync(fixture, 'utf8').replace('typst-spec-first,', '10,').replace('typst-spec-retry,', '10s,'));
const collision = assembleSource(cells, ownSource(cells), () => null).src;
const collisionLive = JSON.parse(page.liveDrawsSource(collision, undefined, undefined, true));
assert.ok(!collisionLive.compileError, collisionLive.compileError);
assert.deepEqual(collisionLive.env.papercut_rankings, report);
