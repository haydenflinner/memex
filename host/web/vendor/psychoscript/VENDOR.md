# Vendored: psychoscript 0.3.0

`js` cards run in PsychoScript, a confined, resumable JavaScript
interpreter (see `src/jscard.worker.ts`). This directory holds its
published build, unmodified.

- Version: 0.3.0, the npm `latest` tag on 2026-11-27.
- Source: https://github.com/anomalyco/psychoscript (MIT, `LICENSE`).
- Tag `v0.3.0`, commit `73bcea7399ba7d5ccad1f9921e8f3545681b327c`.
- Tarball: https://registry.npmjs.org/psychoscript/-/psychoscript-0.3.0.tgz
- Integrity: `sha512-S4VohBlR6aXJtitKUZaYJ0OYs7AHjdKqBGYEL+6YoMU0oBFiVTFw8vTPrFujKBRuhjtj5kNu69CCJ/MBk4eM2g==`
- Provenance: the npm SLSA v1 attestation names the workflow
  `.github/workflows/release.yml` in `anomalyco/psychoscript`, ref
  `refs/heads/dev`, at the commit above. Its subject digest equals the
  tarball's sha512.
- Vendored: 2026-11-27.
- Audit: `AUDIT.md` (verdict: safe with the mitigations it lists; the
  port applies them). The probe scripts are in `audit/`.

## What is here

- `dist/`: the tarball's `package/dist/`, byte for byte. Do not edit it.
  A fix we need goes in host code, or upstream.
- `package.json`, `LICENSE`: from the tarball, unchanged.
- `AUDIT.md`, `audit/`, `VENDOR.md`: ours.

## Dependencies

- `acorn`: `dist/` imports it by bare name. It resolves from
  `host/web/node_modules`, where `acorn` is a direct dependency pinned
  at exactly `8.18.0` (published 2026-07-28). psychoscript 0.3.0 declares
  `8.15.0`. We use the 8.x copy the app already had through `svelte`, so
  the tree holds one acorn. The prelude bytecode check in `audit/`
  passes with 8.18.0.
- `effect`: an optional peer, used only by the `psychoscript/effect`
  entry. The app does not import `dist/effect/`.

## Host-side shims

- `setImmediate`: `dist/runtime/driver.js:60` calls it to yield between
  time slices. Browsers and workers do not have it. `src/psyshim.ts`
  installs a MessageChannel shim before the first program runs.

## How to update

1. `npm view psychoscript versions dist-tags dist.integrity dist.attestations`.
2. Fetch the tarball into a new empty directory outside the repo. Do
   not run anything from it.
3. Check `sha512` of the tarball against `dist.integrity`.
4. Fetch the attestation (`dist.attestations.url`). Check that the SLSA
   statement's subject digest is the tarball's sha512, that the workflow
   is `anomalyco/psychoscript` `.github/workflows/release.yml`, and that
   the commit is the one the `vX.Y.Z` tag points at
   (`gh api repos/anomalyco/psychoscript/tags`).
5. Read the diff of `dist/` against this copy. Rerun the probes in
   `audit/` and update `AUDIT.md`.
6. Replace `dist/`, `package.json` and `LICENSE`. Update this file.
7. Check the `acorn` version the new `package.json` declares.
8. Run `node test/jsprogram.test.ts`, then `node e2e/jscard_try.js`
   and `tools/lina run e2e/jscard_safety_try.lina`, each also with
   `LIT_CSP=1` (through `tools/build-lock`).
