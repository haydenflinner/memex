// node scripts/pair.ts FILE.memex <cmd> [args].
// Thin Node WASM/fs/readline loader leaf for `host/web/memex/pair.lina`
// (`host/web/src/pair.gen.ts`).
import { readFileSync, writeFileSync, renameSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { createInterface } from 'node:readline';
import init, { PageHandle, apiDocs, hashText } from '../../wasm/pkg/literate_wasm.js';
import { gooseCompilerNode } from './goosenode.ts';
import { shokadoNode } from './shokadonode.ts';
import { warmedResolver, web } from './pagesrc.ts';
import { createForger } from './bundleforge.ts';
import { runPairCli, type PairHost } from '../src/pair.gen.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
const gooseCompile = await gooseCompilerNode();
const forger = createForger(PageHandle);

const host: PairHost = {
    readText: (p) => readFileSync(p, 'utf8'),
    writeAtomic: (p, content) => {
        const tmp = `${p}.pair-tmp`;
        writeFileSync(tmp, content);
        renameSync(tmp, p);
    },
    dirname,
    warmedResolver: (extraDirs, seed) => warmedResolver(extraDirs, seed, forger),
    gooseCompile,
    shokadoNode,
    runChecksSource: (src) => new PageHandle().runChecksSource(src),
    liveDrawsSource: (src, a, b, envOnly) => new PageHandle().liveDrawsSource(src, a, b, envOnly),
    typesetMarkup: (markup, w) => new PageHandle().typesetMarkup(markup, w),
    hashText,
    apiDocs,
    writeStdout: (text) => new Promise<void>((r) => process.stdout.write(text, () => r())),
    writeStderr: (text) => {
        process.stderr.write(text);
    },
    readLines: async (onLine) => {
        const rl = createInterface({ input: process.stdin });
        for await (const line of rl) {
            await onLine(line);
        }
    },
    close: () => forger.close(),
};

const code = await runPairCli(host, process.argv.slice(2));
process.exit(code);
