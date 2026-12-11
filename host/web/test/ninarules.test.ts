// node test/ninarules.test.ts. The rule modules under rules/ are Nina,
// and their tests are their own `check` lines. This harness runs every
// rules/*.lina through `scripts/pair.ts FILE check`, the same command
// a person runs, so a new rule file needs no TypeScript to be tested.
//
// A file fails when it does not compile, when a check fails or is not
// reached, or when it has no check at all: rules with no facts are not
// tested rules. test/NAME.gen.test.ts proves the same checks against the
// TypeScript that tsgen ejects (see test/tsgen_fresh.test.ts).
import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { web } from '../scripts/pagesrc.ts';

interface CheckReport {
    compileError: string | null;
    missing: string[];
    results: { name: string; line: number; ok: boolean; message: string; notReached: boolean }[];
}

const rules = readdirSync(join(web, 'rules'))
    .filter((f) => f.endsWith('.lina'))
    .sort();

test('rules/ holds at least one rule module', () => {
    assert.notEqual(rules.length, 0);
});

for (const file of rules) {
    test(`rules/${file}: every check passes in the Nina VM`, () => {
        const out = execFileSync(process.execPath, ['--experimental-strip-types', 'scripts/pair.ts', join('rules', file), 'check'], {
            cwd: web,
            maxBuffer: 16 * 1024 * 1024,
        }).toString();
        const rep = JSON.parse(out) as CheckReport;
        assert.equal(rep.compileError, null, `rules/${file} does not compile:\n${rep.compileError}`);
        assert.deepEqual(rep.missing, [], `rules/${file} uses pages that do not resolve`);
        assert.notEqual(rep.results.length, 0, `rules/${file} has no check lines`);
        const bad = rep.results.filter((r) => !r.ok || r.notReached).map((r) => `rules/${file}:${r.line}: check ${r.name}: ${r.notReached ? 'not reached' : r.message}`);
        assert.deepEqual(bad, []);
    });
}
