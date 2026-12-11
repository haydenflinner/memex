// node test/proofgate.test.ts. The publish gate (app/proofs.ts) with the
// real proof kernel: a page with no proof card passes without loading the
// kernel, a kernel that does not load refuses (the gate fails closed), a
// verified proof passes, and a failure the hash catches and one only the
// kernel catches both refuse, naming the theorem.
//
// proofs.ts imports the kernel through a vite `?url` import and its state
// is a `.svelte.ts` rune class, so it loads through a vite SSR server (the
// agentmode.test.ts pattern). `fetch` is stubbed to read the kernel file:
// node has no page origin for the asset URL.
// r[verify share.proof-gate] r[verify share.proof-gate.names] r[verify share.proof-gate.lazy]
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
import { PROOF_DEMO_CLAIM, PROOF_DEMO_MM, PROOF_DEMO_THEOREM } from '../src/proofdemo.ts';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
let fails = 0;
const ok = (name: string, cond: boolean, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};

const kernelBytes = readFileSync(join(web, 'src/assets/nina-proof-kernel.wasm'));
let fetches = 0;
let kernelUp = false;
globalThis.fetch = (async (url: unknown) => {
    fetches++;
    if (!/nina-proof-kernel/.test(String(url))) throw new Error(`unexpected fetch ${String(url)}`);
    return kernelUp ? new Response(kernelBytes) : new Response('', { status: 404 });
}) as typeof fetch;

const sha = (text: string) => createHash('sha256').update(text).digest('hex');
/// A hidden proof card as the bundle writes it (proofcard.ts), with the
/// manifest hash over `hashOf` (the card text unless a test says).
const proofCard = (id: string, text: string, hashOf = text) => ({
    id,
    kind: 'proof',
    text,
    hidden: true,
    x: 48,
    y: 560,
    w: 760,
    props: {
        'proof.format': 'nina-proof/1',
        'proof.artifact-format': 'metamath-mm',
        'proof.claim': PROOF_DEMO_CLAIM,
        'proof.theorem': PROOF_DEMO_THEOREM,
        'proof.sha256': sha(hashOf),
    },
});
const plain = { id: 'c1', kind: 'code', text: 'fn plain() { 1 }', x: 40, y: 40, w: 400 };
// One letter more in the compressed proof: the step string no longer
// spells a valid proof of id1.
const brokenStep = PROOF_DEMO_MM.replace('AADE $.', 'AADEA $.');

const server = await createServer({
    root: web,
    logLevel: 'silent',
    appType: 'custom',
    server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true, include: [] },
});
try {
    const { proofGate, verifyPageProofs } = await server.ssrLoadModule('/src/app/proofs.ts');

    ok('the step edit changes the artifact', brokenStep !== PROOF_DEMO_MM);

    // A page with no proof card: no kernel, no wait, no refusal.
    ok('no proof card: nothing to verify', (await verifyPageProofs([plain])).length === 0);
    ok('no proof card: the gate passes', (await proofGate([plain], 'list')) === null);
    ok('no proof card: the kernel is never fetched', fetches === 0, `${fetches} fetches`);

    // The kernel does not load: the gate refuses rather than passes.
    const down = await proofGate([plain, proofCard('p1', PROOF_DEMO_MM)], 'list');
    ok('a kernel that does not load refuses', /^not listed: the proof of theorem id1 fails \(proof kernel fetch failed: 404\)$/.test(String(down)), String(down));

    kernelUp = true;
    ok('a verified proof passes', (await proofGate([plain, proofCard('p1', PROOF_DEMO_MM)], 'list')) === null);

    // The hash catches a tampered artifact before the kernel reads it.
    const tampered = await proofGate([proofCard('p1', brokenStep, PROOF_DEMO_MM)], 'list');
    ok('a tampered artifact refuses and names the theorem', /^not listed: the proof of theorem id1 fails \(artifact hash mismatch: card hashes to [0-9a-f]{12}…\)$/.test(String(tampered)), String(tampered));

    // The manifest hash re-stamped over the broken text: only the
    // kernel can refuse it now.
    const kernelSays = await proofGate([proofCard('p1', brokenStep)], 'publish');
    ok('a proof the kernel rejects refuses and names the theorem', kernelSays === 'not published: the proof of theorem id1 fails (Metamath database or proof verification failed)', String(kernelSays));

    // Every failing claim counts; the line names the first.
    const two = await proofGate([proofCard('p1', brokenStep), proofCard('p2', PROOF_DEMO_MM), proofCard('p3', brokenStep, PROOF_DEMO_MM)], 'publish');
    ok('two failing claims: the first is named, the other counted', /^not published: the proof of theorem id1 fails \(Metamath database or proof verification failed\); 1 more claim fails too$/.test(String(two)), String(two));

    // A card that is not hidden would paint on the sheet: malformed.
    const shown = await proofGate([{ ...proofCard('p1', PROOF_DEMO_MM), hidden: false }], 'list');
    ok('a shown proof card refuses', String(shown).includes('proof artifact card is not hidden'), String(shown));
} finally {
    await server.close();
}
console.log(fails ? `${fails} failed` : 'all passed');
process.exit(fails ? 1 : 0);
