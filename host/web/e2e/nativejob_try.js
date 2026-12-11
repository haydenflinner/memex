// A native job, end to end (docs/native-jobs.md): a code card holds a
// Nina program with `fn job()`. The page sends it to the job companion
// on this machine, which runs it with the native `lina`. The log lands
// on the page and the job's output becomes a streamed file card whose
// bytes equal the file the job wrote.
//
// One browser, no host: the file card then serves from this device.
// Needs a `lina` binary (the repo's dev build, MEMEX_JOB_LINA, or PATH).
// r[verify companion.job]
import { createHash } from 'node:crypto';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const root = join(dirname(fileURLToPath(import.meta.url)), '../../..');
let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};
const home = mkdtempSync(join(tmpdir(), 'memex-job-e2e-'));
const TOKEN = 'e2e-token';
const comp = spawn(join(root, 'tools/lina'), ['run', join(root, 'tools/memex-job/memex-job.lina'), '--', 'serve', '--port', '0', '--any-local-origin'], { env: { ...process.env, MEMEX_JOB_HOME: home, MEMEX_JOB_TOKEN: TOKEN }, stdio: ['ignore', 'pipe', 'pipe'] });
let out = '';
comp.stdout.on('data', (d) => (out += d));
comp.stderr.on('data', (d) => (out += d));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let at = '';
for (let i = 0; i < 100 && !at; i++) {
    at = /serving (http:\/\/127\.0\.0\.1:\d+)/.exec(out)?.[1] ?? '';
    if (!at) await sleep(50);
}
const JOB = `use std::process;

// Run one command; a command that fails stops the job.
fn sh(cmd: str, args: [str]) -> int! {
    let code = process::run_attached(cmd, args)?;
    if code != 0 {
        raise f"{cmd} exited with {code}";
    }
    return 0;
}

fn job() -> int! {
    print("building");
    sh("sh", ["-c", "head -c 5300000 /dev/urandom > out/build.bin"])?;
    return 0;
}
`;
const { base: BASE, close } = await serve();
const d = await Driver.launch();
try {
    ok('the companion is up', !!at, out);
    await d.boot(BASE);
    await d.openPage('native-job');
    const card = await d.eval(`(() => { const id = __lit.doc.addCard(40, 40, 520, 'code', ${JSON.stringify(JOB)}); __lit.doc.dirty(); __lit.syncCards(); return id; })()`);
    const run = `(async () => { const m = await __lit.mod('nativejob'); await m.runNativeJob(${JSON.stringify(card)}); return __lit.status; })()`;
    ok('with no companion connected, run says how to start one', /memex job serve/.test(await d.eval(run, true)));
    ok('only a loopback address with a token connects', (await d.eval(`(async () => { const m = await __lit.mod('nativejob'); return [m.connectJobs('https://example.com/#x'), m.connectJobs(${JSON.stringify(at)}), m.connectJobs(${JSON.stringify(`${at}/#${TOKEN}`)})].join(); })()`, true)) === 'false,false,true');
    const first = await d.eval(run, true);
    ok('a program new to this machine asks for a second press', /new to this machine.*Run it again within 10 s/.test(first), first);
    ok('nothing ran on the first press', readdirSync(home).every((f) => f !== 'runs') || readdirSync(join(home, 'runs')).length === 0);
    const second = await d.eval(run, true);
    ok('the second press starts the job', /started/.test(second), second);
    await d.waitFor(`__lit.cards.some((c) => c.kind === 'markdown' && /memex-job: done/.test(c.text))`, { timeout: 60000, label: 'the log card shows the end of the run' });
    const log = await d.eval(`__lit.cards.find((c) => c.kind === 'markdown' && /memex-job: done/.test(c.text)).text`);
    ok('the log card holds what the job printed, inside a fence', /building/.test(log) && /^\*\*job .*\*\* — done/.test(log) && log.includes('```'), log.slice(0, 200));
    await d.waitFor(`__lit.cards.some((c) => c.kind === 'file' && c.text.startsWith('build.bin'))`, { timeout: 60000, label: 'the output becomes a file card' });
    const text = await d.eval(`__lit.cards.find((c) => c.kind === 'file' && c.text.startsWith('build.bin')).text`);
    ok('the card says the size the job wrote', /^size 5300000$/m.test(text) && /^file application\/octet-stream stream:[0-9a-f]{64}$/m.test(text), text.slice(0, 160));
    const run1 = readdirSync(join(home, 'runs'))[0];
    const want = createHash('sha256').update(readFileSync(join(home, 'runs', run1, 'out', 'build.bin'))).digest('hex');
    await d.waitFor(`!!document.querySelector('.filestream a.filedl')`, { timeout: 60000, label: 'the card offers the download' });
    const got = await d.eval(`(async () => {
        const r = await fetch(document.querySelector('.filestream a.filedl').href);
        const b = await r.arrayBuffer();
        return [...new Uint8Array(await crypto.subtle.digest('SHA-256', b))].map((x) => x.toString(16).padStart(2, '0')).join('') + ' ' + b.byteLength;
    })()`, true, 120000);
    ok("the page's file equals the file the job wrote", got === `${want} 5300000`, got);
    ok('the page never ran the job itself', !/process|spawn/i.test(String(await d.eval('__lit.status'))));
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    failed = true;
    console.log('   ', await d.eval(`JSON.stringify({ status: __lit.status, cards: __lit.cards.map((c) => c.kind + ':' + c.text.slice(0, 80)) })`).catch((x) => x.message));
    for (const err of d.consoleErrors.slice(-5)) console.log('   console:', String(err).slice(0, 300));
} finally {
    await d.close().catch(() => {});
    await close();
    comp.kill('SIGTERM');
    rmSync(home, { recursive: true, force: true });
}
console.log(failed ? 'FAIL nativejob' : 'PASS nativejob');
process.exit(failed ? 1 : 0);
