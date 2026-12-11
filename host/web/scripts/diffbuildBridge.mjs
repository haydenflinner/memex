// The [[diff]] page's compile bridge, as a transport-agnostic handler:
// `GET /lit-diffbuild` reports the toolchain descriptor (rustc -Vv
// line, backend/linker content shas, flags) so a client can reproduce
// the build key; `POST` takes {source, mode?} → {key, cached, llvm,
// pliron(b64), log}. The compile engine is diffbuild.mjs, this file
// is only the JSON shell, so the vite middleware (vite.config.ts) and
// a plain node http server (test/diffbuild.test.ts) run identical
// code. The deployed home is a `POST /diff-build` route on the
// `literate --serve` companion (host/app/src/serve.rs) speaking this
// same protocol.
//
// Origin policy lives with the caller: vite checks sameOrigin (see
// vite.config.ts, the dev-server guard); a serve.rs port would reuse
// origin_allowed. The handler itself assumes the caller vetted the
// origin. A POST here runs rustc, which is a local-shell capability,
// not a read.

import { toolchainCaps, compilePair } from './diffbuild.mjs';

const json = (res, code, body) => {
    res.statusCode = code;
    res.setHeader('content-type', 'application/json');
    res.end(JSON.stringify(body));
};

/// Node http handler, returns true when the request was for the
/// bridge path (caller may chain other routes after `next()`).
export async function handleDiffBuild(req, res, { path = '/lit-diffbuild' } = {}) {
    const url = new URL(req.url ?? '', 'http://x');
    if (url.pathname !== path) return false;
    try {
        if (req.method === 'GET') {
            json(res, 200, await toolchainCaps());
            return true;
        }
        if (req.method !== 'POST') {
            res.statusCode = 405;
            res.end('lit-diffbuild: GET or POST');
            return true;
        }
        let body = '';
        for await (const chunk of req) body += chunk;
        if (body.length > 4 * 1024 * 1024) {
            res.statusCode = 413;
            res.end('source too large');
            return true;
        }
        const { source, mode } = JSON.parse(body || '{}');
        if (typeof source !== 'string' || !source.trim()) {
            json(res, 400, { error: 'expected {source: "…rust…"}' });
            return true;
        }
        const m = await compilePair({ source, mode });
        // Native runs happen bridge-side, a browser can't exec. The
        // exe bytes stay server-side; the run diff IS the artifact.
        json(res, 200, {
            v: 1, key: m.key, cached: m.cached, mode: m.mode, ms: m.ms,
            llvm: m.mode === 'native' ? null : Buffer.from(m.llvm.bytes).toString('base64'),
            pliron: m.mode === 'native' ? null : Buffer.from(m.pliron.bytes).toString('base64'),
            run: m.run ?? null,
            log: m.log,
        });
    } catch (e) {
        json(res, e?.log ? 422 : 500, { error: String(e?.message ?? e), log: e?.log });
    }
    return true;
}
