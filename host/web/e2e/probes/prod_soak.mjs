// Long soak of real nina.family: JS heap, DOM, per-renderer RSS+CPU,
// renderer PID churn (crash/reload detection). Strictly this instance.
import { Driver } from '../drive.js';
import { execSync } from 'node:child_process';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
const target = process.env.LIT_TARGET ?? 'https://nina.family/';
await d.navigate(target);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });

const parent = execSync(`pgrep -f "user-data-dir=.*literate-e2e" | head -1`, { encoding: 'utf8' }).trim();
console.log('up:', target, '| chrome pid:', parent || '?', '|', new Date().toISOString());

function kids() {
    try {
        const pids = execSync(`pgrep -P ${parent}`, { encoding: 'utf8' }).trim().split('\n').filter(Boolean);
        if (!pids.length) return [];
        const out = execSync(`ps -o pid,rss,pcpu,command -p ${pids.join(',')}`, { encoding: 'utf8' });
        return out.trim().split('\n').slice(1).filter(Boolean).map((l) => {
            const type = l.match(/--type=(\w+)/)?.[1] ?? 'child';
            const m = l.trim().split(/\s+/);
            return `${m[0]}:${(parseInt(m[1]) / 1024).toFixed(0)}MB@${m[2]}%[${type}]`;
        });
    } catch {
        return ['(ps fail)'];
    }
}

const t0 = Date.now();
for (let i = 0; i < 120; i++) {
    const v = await d
        .eval(`(() => ({ js: +(performance.memory.usedJSHeapSize/1e6).toFixed(0),
                        dom: document.getElementsByTagName('*').length,
                        page: __lit.shelf?.names?.[__lit.pageId] ?? __lit.pageId,
                        status: __lit.status }))()`, true)
        .catch((e) => ({ err: String(e).slice(0, 120) }));
    console.log(`t+${Math.round((Date.now() - t0) / 1000)}s`, JSON.stringify(v), '|', kids().join(' '));
    await sleep(30000);
}
await d.close().catch(() => {});
process.exit(0);
