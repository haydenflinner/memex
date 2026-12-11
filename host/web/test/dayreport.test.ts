// node test/dayreport.test.ts. The git-derived day report's bundle shape:
// generated source parses, the letter ontology and internal evidence are
// planted separately, and the zoom strip is narrow by authored allotment.
import { recorder, server } from './bundleharness.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : `. ${detail}`}`);
    if (!ok) failed++;
};

try {
    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const spec = bundle.bundleSpecByName('parts/day-report') as
        | { build?: (d: unknown, ctx: { paperW: number }) => Promise<void> | void }
        | undefined;
    check('day report: bundle page is registered', !!spec?.build);
    const r = recorder();
    await spec?.build?.(r.d, { paperW: 1700 });

    const visible = r.cards.filter((c) => !c.internal && c.x < 1700 && c.kind !== 'paper');
    const prose = visible.filter((c) => c.kind === 'prose');
    const zooms = visible.filter((c) => c.kind === 'zoomlane');
    check('day report: ten prose cards carry the print ontology', prose.length === 10, String(prose.length));
    check('day report: ten lane zoom cards form the token strip', zooms.length === 10, String(zooms.length));
    check(
        'day report: the strip is narrow by allotment and stays on the sheet',
        zooms.every((c) => c.w < 230 && c.y === 1860 && c.x + c.w <= 1666),
        zooms.map((c) => `${c.x}+${c.w}`).join(','),
    );
    check(
        'day report: zoom cards carry lane, outcome, proof and token fields',
        zooms.every((c) => c.text.split('|').length === 4) && zooms[0]?.text.includes('native calling|browser-to-browser') === true,
        zooms[0]?.text,
    );
    check(
        'day report: visible cards do not overlap',
        (() => {
            for (let i = 0; i < visible.length; i++)
                for (let j = i + 1; j < visible.length; j++) {
                    const a = visible[i];
                    const b = visible[j];
                    const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
                    const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
                    if (ox > 0 && oy > 0) return false;
                }
            return true;
        })(),
        visible.map((c) => `${c.kind}@${c.x},${c.y},${c.w}x${c.h}`).join(';'),
    );

    const ledger = r.cards.find((c) => c.kind === 'data' && c.text.startsWith('commit_ledger'));
    const devlogs = r.cards.find((c) => c.kind === 'data' && c.text.startsWith('devlog_index'));
    const lanes = r.cards.find((c) => c.kind === 'data' && c.text.startsWith('lane_summary'));
    const provenance = r.cards.find((c) => c.kind === 'data' && c.text.startsWith('generation_provenance'));
    check(
        'day report: full evidence stays internal',
        !!ledger?.internal && !!devlogs?.internal && !!lanes?.internal && !!provenance?.internal,
        [ledger?.internal, devlogs?.internal, lanes?.internal, provenance?.internal].join(','),
    );
    check(
        'day report: the ledger carries all 168 rows plus its header',
        (ledger?.text.split('\n').length ?? 0) === 170 && ledger?.text.includes('5ce445663,Merge pull request #93 from haydenflinner/devin/1796555480-android-mic-permission') === true,
        String(ledger?.text.split('\n').length),
    );
    check(
        'day report: lane input keeps worker names through the machine table',
        lanes?.text.includes('lane,worker,token,outcome,anchors') === true && lanes?.text.includes('retellpresence/edgefix') === true,
        lanes?.text.split('\n').slice(0, 3).join(' | '),
    );
} finally {
    await server.close();
}

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
