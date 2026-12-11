// r[verify app.check-marks]
import { deepStrictEqual, equal } from 'node:assert/strict';
import test from 'node:test';
import type { CheckResult } from '../src/page.ts';
import { checkReportFixture } from './checkreportfixture.ts';

test('one span scan places the gutter marks and comets for a check report', async (t) => {
    const { app, rt, server, marks, fx, mount, report } = await checkReportFixture();
    t.after(() => server.close());
    const a = 'fn answer() -> int {\n    42\n}\ncheck answer() == 42';
    const b = 'check 1 == 2\ncheck false';
    mount([
        { id: 'a', kind: 'code', text: a },
        { id: 'prose', kind: 'prose', text: 'not part of the concatenation' },
        { id: 'b', kind: 'code', text: b },
    ], 'indent');
    rt.ownPad = 3;
    rt.ownSegLines = [{ from: a.length + 2, to: a.length + 2 + b.length, line: 14, lineFrom: 6 }];
    let scans = 0;
    app.cards = new Proxy(app.cards, {
        get(target, key, receiver) {
            if (key === 'filter') scans++;
            return Reflect.get(target, key, receiver);
        },
    });

    const result = (line: number, name: string, extra: Partial<CheckResult> = {}): CheckResult =>
        ({ line, name, ok: true, left: '', right: '', message: '', ...extra });
    await report({ compileError: null, summary: '', results: [
        result(7, 'answer'),
        result(8, 'separator'),
        result(9, 'included check'),
        result(14, 'mismatch', { ok: false, message: '1 != 2', operands: [1, 2] }),
        result(15, 'guarded', { ok: false, notReached: true, message: 'not reached' }),
        result(16, 'after the cards'),
    ] }, [{ start: 9, page: 'included' }, { start: 14, page: '' }]);

    deepStrictEqual([...marks], [
        ['a', [{ line: 3, ok: true, todo: false, tip: '✓ answer', msg: undefined, ops: false }]],
        ['b', [
            { line: 1, ok: false, todo: false, tip: '✕ mismatch — 1 != 2 — click for the values', msg: '1 != 2', ops: true },
            { line: 2, ok: false, todo: true, tip: '○ guarded — not reached', msg: 'not reached', ops: false },
        ]],
    ]);
    deepStrictEqual(fx, [['a', 'def answer() -> int:\n    42\n'.length], ['b', 0], ['b', 'check 1 == 2\n'.length]]);
    equal(scans, 1);

    await report({ compileError: null, summary: '', results: [] }, [], '');
    equal(marks.size, 0);
    equal(scans, 1);
});
