// Run a browser test that is written as a Nina page.
//
//     node e2e/scene_run.js scenes/send-terms.lina          # run it
//     node e2e/scene_run.js scenes/send-terms.lina --plan   # print the steps, no browser
//
// A scene page (e2e/scenes/*.lina, `use "e2e-kit"`) builds one `Scene`
// value: actors, steps and expectations as data. This runner evaluates
// the page with the same code path as `scripts/pair.ts`, runs the
// page's own `check` lines, and then drives real browsers on a real
// keeper and relay (livenet.js) with real input (drive.js). The
// scenario lives in Nina. The JavaScript here is one loop over the
// kit's steps, and scene_probes.js is the kit's probes.
//
// A scene's stub (`scene_<name>_try.js`) gives tools/big-vps-e2e and
// the showcase list a script name, and gives tracey the scene's
// `r[verify …]` markers in a `.js` file. The runner compares those
// markers with the scene's `verifies` list.
import { mkdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { elapse } from './drive.js';
import { argOf, elJs, passes, read, reading, words } from './scene_probes.js';

const E2E = dirname(fileURLToPath(import.meta.url));
const js = JSON.stringify;
const N = '__lit.network()';

/** Evaluate a scene page: its checks, then its `WIRE` value. */
export async function loadScene(path) {
    const { default: init, PageHandle } = await import('../../wasm/pkg/literate_wasm.js');
    const { assembleSource } = await import('../src/assemble.ts');
    const { litResolver, web } = await import('../scripts/pagesrc.ts');
    await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
    const text = readFileSync(path, 'utf8');
    const { src, missing } = assembleSource([{ kind: 'code', text }], text, litResolver([dirname(path)]));
    if (missing.length) throw new Error(`${path}: no page for use "${missing.join('", "')}"`);
    const rep = JSON.parse(new PageHandle().runChecksSource(src));
    if (rep.compileError) throw new Error(`${path} does not compile:\n${rep.compileError}`);
    const failed = (rep.results ?? []).filter((r) => !r.ok);
    if (failed.length) throw new Error(`${path}: ${failed.map((r) => `check on line ${r.line} failed: ${r.name} (${r.message})`).join('\n')}`);
    const env = JSON.parse(new PageHandle().liveDrawsSource(src, undefined, undefined, true)).env ?? {};
    if (typeof env.WIRE !== 'string') throw new Error(`${path}: the page must end with \`let WIRE = scene_json(SCENE)\``);
    return { scene: JSON.parse(env.WIRE), checks: rep.summary };
}

/** The `r[verify id]` ids a stub carries must be the scene's own list. */
function markerFault(scene, stub) {
    if (!stub) return '';
    const have = [...readFileSync(fileURLToPath(stub), 'utf8').matchAll(/r\[verify ([\w.-]+)\]/g)].map((m) => m[1]).sort();
    const want = [...scene.verifies].sort();
    return js(have) === js(want) ? '' : `the stub marks ${have.join(' ') || 'nothing'}; the scene verifies ${want.join(' ') || 'nothing'}`;
}

function plan(steps, depth = 1) {
    for (const s of steps) {
        const { variant, then, ...rest } = s;
        console.log(`${'  '.repeat(depth)}${variant} ${js(rest).slice(0, 150)}`);
        if (then) plan(then, depth + 1);
    }
}

/** Run one scene. Resolves the number of failed facts. */
export async function runScene(path, { stub = null, planOnly = false, startNet = null } = {}) {
    const file = [resolve(path), join(E2E, path)].find((p) => existsSync(p)) ?? path;
    const { scene, checks } = await loadScene(file);
    console.log(`scene ${scene.name}: ${scene.actors.length} actors, ${scene.steps.length} steps, ${scene.checks} facts, ${scene.js} uses of JavaScript; its own ${checks}`);
    const fault = markerFault(scene, stub);
    if (fault) throw new Error(fault);
    if (planOnly) return plan(scene.steps), 0;

    const SHOTS = process.env.LIT_SHOTS ?? '';
    if (SHOTS) mkdirSync(SHOTS, { recursive: true });
    // `startNet` is a seam for a run with no browser (a fake net).
    const net = await (startNet ?? (await import('./livenet.js')).startNet)();
    const results = [];
    // Each line prints when it is known, so a run that is cut short
    // still says how far it got.
    const ok = (name, cond, detail = '') => {
        const line = `${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`;
        results.push(line);
        console.log(line);
    };
    const kept = {};
    const by = {};
    const phone = (who) => scene.actors.find((a) => a.name === who).device.variant === 'Phone';
    const shot = async (who, name) => {
        if (!SHOTS) return;
        const s = await by[who].send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(s.data, 'base64'));
    };
    const pageJs = (page) => (page.variant === 'Named' ? `__lit.openPage(${js(argOf(page.name, kept))})` : `__lit.openPageId(${js(argOf(page.id, kept))})`);
    /// A claim that does not hold, in words. `''` when it holds.
    const miss = async ({ who, probe, want }) => {
        const v = await read(by[who], probe, kept);
        return passes(v, want, kept) ? '' : `${who}: ${words(probe)} is ${js(v)}, not ${words(want)}`;
    };

    const STEPS = {
        Part: (s) => console.log(`── ${s.title} ──`),
        async Become(s, d) {
            // Each is a round trip to the keeper. On a loaded box one took
            // more than the driver's 30 s (devlog-scenes-2026-12-08, run 8).
            await d.eval(`${N}.create(${js(s.handle)})`, true, 120000);
            const err = await d.eval(`${N}.claim(${js(s.handle)})`, true, 120000);
            if (err) throw new Error(`claim ${s.handle}: ${err}`);
        },
        Open: (s, d) => d.openPage(s.page),
        async TryOpen(s, d) {
            const status = await d.eval(`(async () => { try { await ${pageJs(s.page)}; } catch {} return __lit.status; })()`, true);
            if (s.status_as) kept[s.status_as] = status;
        },
        OpenLink: (s, d) => d.eval(`${N}.openLink(${js(argOf(s.url, kept))})`, true),
        async OpenFiled(s, d) {
            const id = await read(d, { variant: 'Filed', roster: s.roster }, kept);
            // The filing's own open may still be in flight. A tap before
            // the first bytes land answers "hasn't loaded yet".
            for (let i = 0; i < 10; i++) {
                if (await d.eval(`!!__lit.doc && __lit.doc.id === ${js(id)}`, true)) break;
                await d.eval(`__lit.openPageId(${js(id)})`, true);
                await elapse(2000, 'the page fills');
            }
        },
        async SendTo(s, d) {
            kept[s.result_as] = (await d.eval(`${N}.send([{ kind: 'handle', handle: ${js(s.handle)} }], ${js(s.role)})`, true)) ?? null;
        },
        Js: (s, d) => d.eval(s.expr, true),
        AddCard: (s, d) => d.eval(`__lit.doc.addCard(${s.x}, ${s.y}, ${s.w}, ${js(s.kind)}, ${js(s.text)}); __lit.syncCards()`, true),
        Press: (s, d) => (phone(s.who) ? d.tapQuery(elJs(s.el)) : d.clickQuery(elJs(s.el))),
        Type: (s, d) => d.typeKeys(s.text),
        Key: (s, d) => d.key(s.key),
        async Wait(s) {
            const { who, probe, want } = s.claim;
            const r = reading(probe, kept);
            const timeout = s.within * 1000;
            if ('value' in r) {
                if (!passes(r.value, want, kept)) throw new Error(`${s.label}: ${words(probe)} is ${js(r.value)}`);
                return;
            }
            const got = await by[who].poll(r.expr, (v) => passes(r.post(v), want, kept), { timeout });
            if (!got.ok) throw new Error(`waitFor timed out after ${timeout}ms: ${s.label} — ${who}: ${words(probe)} last read ${js(got.value)}` + (got.err ? ` — last error ${got.err.message.split('\n')[0].slice(0, 200)}` : ''));
        },
        async Remember(s, d) {
            kept[s.name] = await read(d, s.probe, kept);
        },
        async Check(s) {
            const missed = [];
            for (const c of s.claims) missed.push(await miss(c));
            ok(s.label, missed.every((m) => !m), missed.filter(Boolean).join('; '));
        },
        Elapse: (s) => elapse(s.time * 1000, s.why),
        Shot: (s) => shot(s.who, s.name),
        async When(s) {
            if (kept[s.name]) await run(s.then);
        },
    };
    async function run(steps) {
        for (const s of steps) {
            if (!STEPS[s.variant]) throw new Error(`no step ${s.variant}`);
            try {
                await STEPS[s.variant](s, by[s.who]);
            } catch (e) {
                // A driver error names no step. Say which one it stopped.
                if (e instanceof Error && s.variant !== 'When' && s.variant !== 'Wait') e.message = `${s.variant}${s.who ? ` by ${s.who}` : ''}: ${e.message}`;
                throw e;
            }
        }
    }

    try {
        const drivers = await net.browsers(scene.actors.length);
        for (const [i, a] of scene.actors.entries()) {
            const d = (by[a.name] = drivers[i]);
            const mobile = a.device.variant === 'Phone';
            await d.send('Emulation.setDeviceMetricsOverride', { width: a.device.w, height: a.device.h, deviceScaleFactor: 1, mobile });
            if (mobile) await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
        }
        for (const a of scene.actors) await by[a.name].boot(net.url);
        for (const a of scene.actors) await by[a.name].waitFor(`${N}.connected`, { timeout: 120000, label: 'linked to the host' });
        await run(scene.steps);
    } catch (e) {
        ok('the run did not throw', false, e instanceof Error ? e.message : String(e));
        for (const a of scene.actors) {
            const d = by[a.name];
            if (!d) continue;
            console.log(`  ${a.name} status: ${await d.eval('__lit.status').catch(() => '?')}`);
            console.log(`  ${a.name} console: ${(d.consoleAll ?? []).slice(-6).join(' | ').slice(0, 900)}`);
            await shot(a.name, `${scene.name}-fail-${a.name}`).catch(() => {});
        }
    } finally {
        await net.stop();
    }
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    return fails;
}

/** What a stub calls: run the scene and exit the way the suites do. */
export async function main(path, opts = {}) {
    let fails = 1;
    try {
        fails = await runScene(path, opts);
    } catch (e) {
        console.log(`FAIL the scene loads — ${e instanceof Error ? e.message : String(e)}`);
        console.log('0/1 ok');
    }
    process.exit(fails ? 1 : 0);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
    const args = process.argv.slice(2);
    const path = args.find((a) => !a.startsWith('--'));
    if (!path) {
        console.error('usage: node e2e/scene_run.js <scene.lina> [--plan]');
        process.exit(2);
    }
    await main(path, { planOnly: args.includes('--plan') });
}
