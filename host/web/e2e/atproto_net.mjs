// A local atproto network for e2e/atproto_try.js: one PLC directory, one
// PDS, two accounts. It runs until it is stopped, and its state is in
// memory: each start makes new accounts with new DIDs.
//
// It needs `@atproto/dev-env`, which this package does not depend on
// (it is about 370 MB installed). Install it in a scratch directory and
// run this file from there, so node resolves the import:
//
//     mkdir /tmp/atp && cd /tmp/atp && npm init -y && npm install @atproto/dev-env
//     cp <repo>/host/web/e2e/atproto_net.mjs . && node atproto_net.mjs /tmp/atp-net.json
//
// The argument is where to write the JSON that atproto_try.js reads
// (`ATP_NET`): the two service URLs and each account's handle,
// password and DID. The line `READY …` on stdout means it is up.
import { TestNetworkNoAppView } from '@atproto/dev-env';
import { writeFileSync } from 'node:fs';
const net = await TestNetworkNoAppView.create({ pds: { port: 2583 }, plc: { port: 2582 } });
const mk = async (handle, password) => {
    const r = await fetch(`${net.pds.url}/xrpc/com.atproto.server.createAccount`, {
        method: 'POST', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ handle, password, email: `${handle.split('.')[0]}@example.com` }),
    });
    const j = await r.json();
    if (!r.ok) throw new Error(JSON.stringify(j));
    return { handle, password, did: j.did, accessJwt: j.accessJwt };
};
const alice = await mk('alice.test', 'alice-pass');
const bob = await mk('bob.test', 'bob-pass');
const info = { pds: net.pds.url, plc: net.plc.url, alice, bob, lexiconAuthority: !!net.lexiconAuthority };
writeFileSync(process.argv[2] ?? 'net.json', JSON.stringify(info, null, 2));
console.log('READY', JSON.stringify({ pds: info.pds, plc: info.plc, alice: alice.did, bob: bob.did, lexiconAuthority: info.lexiconAuthority }));
process.on('SIGTERM', async () => { await net.close(); process.exit(0); });
setInterval(() => {}, 1 << 30);
