// caps.test.ts. The capability ledger, exercised through the real
// wasm PageHandle: records live in the doc's `caps` list (one map per
// grant) and the semantics live in literate_page::caps so every replica
// enforces identically. Needs `npm run wasm:lite` once; skips with a
// note when the lite pkg isn't built.
// r[verify caps.ledger] r[verify caps.signed] r[verify caps.lifecycle] r[verify caps.rights]
import { readFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

let pass = 0, fail = 0;
const ok = (cond: boolean, label: string) => {
    if (cond) pass++;
    else { fail++; console.log(`❌ ${label}`); }
};
const eq = <T>(a: T, b: T, label: string) => ok(JSON.stringify(a) === JSON.stringify(b), `${label}: ${JSON.stringify(a)} != ${JSON.stringify(b)}`);

const pkgJs = join(dirname(fileURLToPath(import.meta.url)), '../../wasm/pkg-lite/literate_wasm.js');
const pkgBin = pkgJs.replace(/\.js$/, '_bg.wasm');
if (!existsSync(pkgJs) || !existsSync(pkgBin)) {
    console.log('caps: wasm pkg-lite not built — skipping (npm run wasm:lite)');
    process.exit(0);
}
const wasm = await import(pkgJs);
wasm.initSync({ module: readFileSync(pkgBin) });
const { PageHandle, capsMsgCapId } = wasm;

const caps = (p) => JSON.parse(p.capsJson());

// — signed-by-construction: `iss`/`sig` attest each grant; the first
//   stamp pins `meta.owner`; forged or unsigned records satisfy
//   nothing. Node's crypto does the signing (`ed25519.<b64url-pub>`
//   iss, the same shape secrets.ts mints).
const { generateKeyPairSync, sign: nSign } = await import('node:crypto');
const kp = generateKeyPairSync('ed25519');
const kp2 = generateKeyPairSync('ed25519');
const pubOf = (k) => Buffer.from(k.publicKey.export({ format: 'der', type: 'spki' })).subarray(-32);
const owner = `ed25519.${pubOf(kp).toString('base64url')}`;
const wrong = `ed25519.${pubOf(kp2).toString('base64url')}`;
const stamp = (p, id, iss = owner, key = kp.privateKey) =>
    p.capsStamp(id, iss, Buffer.from(nSign(null, Buffer.from(p.capsSignPayload(id, iss)), key)).toString('base64'));

// — the ledger starts empty; every page carries the `caps` layer —
const page = new PageHandle();
eq(caps(page), [], 'fresh page: no grants');
page.capsEnsure();
const layers = JSON.parse(page.layersJson());
ok(layers.some((l) => l.id === 'caps' && l.visible !== false), 'caps layer registered + visible');
page.capsEnsure(); // idempotent
eq(JSON.parse(page.layersJson()).filter((l) => l.id === 'caps').length, 1, 'ensure is a no-op twice');
page.setLayerVisible('caps', false);
ok(JSON.parse(page.layersJson()).find((l) => l.id === 'caps').visible === false, 'layer eyeball hides the box');

// — mint: a grant lands as a record, stamped by the owner —
eq(page.capsAdd('deposit', 'vm:aaaa1111', 'any'), 'c1', 'mint returns c1');
stamp(page, 'c1');
eq(page.capsMintDeposit('blob:bbbb2222cccc3333', null), 'c2', 'deposit mint returns c2');
stamp(page, 'c2');
let cs = caps(page);
eq(cs.length, 2, 'two records');
eq([cs[0].id, cs[0].right, cs[0].target, cs[0].holder, cs[0].state], ['c1', 'deposit', 'vm:aaaa1111', 'any', 'open'], 'first record fields');
eq(cs[1].target, 'vm:bbbb2222', 'vm target is the clip hash8');
eq(cs[1].holder, 'any', 'deposit held by any');

// — a re-recorded greeting withdraws the old clip's invite —
eq(page.capsMintDeposit('blob:dddd4444eeee', 'blob:bbbb2222cccc3333'), 'c3', 're-mint → c3');
stamp(page, 'c3');
cs = caps(page);
eq(cs.find((c) => c.id === 'c2').state, 'revoked', 'old clip invite revoked');
eq(cs.find((c) => c.id === 'c1').state, 'open', 'unrelated grants untouched');
eq(cs.find((c) => c.id === 'c3').state, 'open', 'new invite open');

// — the reply affordance gate —
eq(JSON.parse(page.capsDepositFor('blob:dddd4444eeee')).id, 'c3', 'open cap found for current clip');
eq(page.capsDepositFor('blob:bbbb2222cccc3333'), 'null', 'revoked clip offers nothing');

// — revoke / state flips —
eq(page.capsSetState('c3', 'revoked'), true, 'revoke returns true');
eq(page.capsSetState('zzz', 'revoked'), false, 'unknown id → false');
eq(caps(page).find((c) => c.id === 'c3').state, 'revoked', 'state flipped');
try {
    page.capsSetState('c3', 'bogus');
    ok(false, 'bad state throws');
} catch { ok(true, 'bad state throws'); }

// — records grow fields without a grammar: `until`/`uses`/`burned`/
//   `iss`/`rev`/`sig` serialize as null when absent; anything else is additive —
eq(
    Object.keys(caps(page)[0]).sort(),
    ['burned', 'holder', 'id', 'iss', 'rev', 'right', 'sig', 'state', 'target', 'until', 'uses'],
    'record shape',
);

// — sync: two replicas mint concurrently, both records land —
const a = new PageHandle();
const b = new PageHandle();
a.capsAdd('deposit', 'vm:peerA', 'any');
b.capsAdd('sync', 'self', 'ticket:zz99yy');
const ua = a.exportSince(new Uint8Array());
const ub = b.exportSince(new Uint8Array());
a.importUpdate(ub);
b.importUpdate(ua);
eq(caps(a).length, 2, 'replica a sees both grants');
eq(caps(b).length, 2, 'replica b sees both grants');
ok(caps(a).some((c) => c.target === 'vm:peerA') && caps(a).some((c) => c.holder === 'ticket:zz99yy'), 'both records merged');

// — punch cards: `uses` counts down, then the grant stops answering —
const shot = new PageHandle();
const shotId = shot.capsAdd('write', 'self', 'key:once');
shot.capsSetUses(shotId, 1);
stamp(shot, shotId); // until/uses are signed. Stamp after they're final
eq(caps(shot).find((c) => c.id === shotId).uses, 1, 'uses minted');
ok(shot.capsPermits('write', 'self', 'anyone', 'once'), 'one-shot key permits');
eq(shot.capsPermitGrant('write', 'self', 'anyone', 'once'), shotId, 'permit names the grant');
ok(shot.capsConsume(shotId), 'consume spends it');
eq(caps(shot).find((c) => c.id === shotId).state, 'consumed', 'consumed at zero');
ok(!shot.capsPermits('write', 'self', 'anyone', 'once'), 'spent key no longer permits');
ok(!shot.capsConsume(shotId), 'consumed card is done spending');
ok(!shot.capsConsume('zzz'), 'unknown id → false');

// — rights are orthogonal: a `write` grant is a blind pen, not sight —
const box = new PageHandle();
const deadPub = box.capsAdd('publish', 'self', 'public');
stamp(box, deadPub);
box.capsSetState(deadPub, 'revoked');
const pen = box.capsAdd('write', 'self', 'key:pen9');
stamp(box, pen);
ok(box.capsPermits('write', 'self', 'someone', 'pen9'), 'blind pen writes');
ok(!box.capsPublishAllows('someone', 'pen9'), 'blind pen cannot read');
ok(box.capsPublishAnyOpen(), 'drop box still has wire business');
const sightId = box.capsAdd('publish', 'self', 'key:pen9');
stamp(box, sightId);
ok(box.capsPublishAllows('someone', 'pen9'), 'publish under the same token grants sight');
box.capsSetState(sightId, 'revoked');
ok(!box.capsPublishAllows('someone', 'pen9'), 'sight revokes apart from the pen');
ok(box.capsPermits('write', 'self', 'someone', 'pen9'), 'pen still writes after sight revoked');

// consume: `// msg cap:cN` records the exercise
eq(capsMsgCapId('// msg cap:c3 — thanks!\nvideo webm blob:x\n'), 'c3', 'msg names its cap');
eq(capsMsgCapId('// msg — plain\n'), undefined, 'cap-less msg → null');
eq(capsMsgCapId('// vm — greeting\n'), undefined, 'greeting → null');

// — an unstamped grant is un-minted: it satisfies nothing until its
//   owner signs it, on an unpinned ledger same as a pinned one —
const sp = new PageHandle();
const g1 = sp.capsAdd('publish', 'self', 'key:ring');
eq(sp.capsOwner(), undefined, 'fresh ledger is unpinned');
ok(!sp.capsPermits('publish', 'self', 'anyone', 'ring'), 'unsigned record satisfies nothing');
eq(stamp(sp, g1), true, 'first stamp lands');
eq(sp.capsOwner(), owner, 'first stamp pins meta.owner');
ok(sp.capsPublishAllows('anyone', 'ring'), 'stamped record satisfies');

// — unsigned minted on a stamped ledger reads as un-minted too —
const g2 = sp.capsAdd('publish', 'self', 'key:late');
ok(!sp.capsPublishAllows('anyone', 'late'), 'unsigned mint satisfies nothing');
eq(JSON.parse(sp.capsUnsigned()), [g2], 'unsigned sweep finds it');
eq(stamp(sp, g2), true, 'restamp attests it');
ok(sp.capsPublishAllows('anyone', 'late'), 'restamped record satisfies');
eq(JSON.parse(sp.capsUnsigned()), [], 'sweep clean');

// — forgery fails closed —
const g3 = sp.capsAdd('publish', 'self', 'key:forge');
eq(stamp(sp, g3, owner, kp2.privateKey), false, 'sig under a different key is refused');
ok(JSON.parse(sp.capsUnsigned()).includes(g3), 'refused stamp stays unsigned');
try {
    stamp(sp, g3, wrong, kp2.privateKey);
    ok(false, 'foreign iss throws');
} catch {
    ok(true, 'foreign iss throws — iss must equal the pinned owner');
}
// Tampering with a signed field breaks the attestation.
sp.capsSetUntil(g1, Date.now() + 60_000);
ok(!sp.capsPublishAllows('anyone', 'ring'), 'mutated signed field stops satisfying');
ok(JSON.parse(sp.capsForged()).includes(g1), 'tampered record is forged');
eq(stamp(sp, g1), true, 'honest edit restamps');
ok(sp.capsPublishAllows('anyone', 'ring'), 'restamped edit satisfies again');
// g3 was never attested. An unsigned mint is the same fail-closed
// class as a bad sig, so it lists as forged until stamped.
ok(JSON.parse(sp.capsForged()).includes(g3), 'unsigned mint lists as forged');
eq(stamp(sp, g3), true, 'g3 stamps under the owner');
eq(JSON.parse(sp.capsForged()), [], 'forgery list clean after restamp');

// — the pin and stamps ride the merge —
const replica = new PageHandle();
replica.importUpdate(sp.exportSince(new Uint8Array()));
eq(replica.capsOwner(), owner, 'meta.owner syncs');
ok(replica.capsPublishAllows('anyone', 'ring'), 'replica verifies the same signature');

console.log(`caps: ${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
