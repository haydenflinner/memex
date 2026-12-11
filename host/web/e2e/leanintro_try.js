// Lean-for-programmers page end to end: the lesson renders, two hidden
// Metamath artifacts verify locally, and its own button cards tamper
// with and restore the real proof bytes. Set LITERATE_E2E_SHELL=1 to
// run without WebGPU; this path is DOM-only.
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}
const js = JSON.stringify;

async function shot(driver, path) {
    const png = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(path, Buffer.from(png.data, 'base64'));
    console.log(`shot: ${path}`);
}

async function pressButton(driver, label) {
    const sel = `.kindface[data-kind="button"][aria-label="${label}"]`;
    await driver.waitFor(`document.querySelector(${JSON.stringify(sel)})?.getAttribute('role') === 'button'`, {
        timeout: 15000,
        label: `${label} is an active button`,
    });
    await driver.eval(`document.querySelector(${JSON.stringify(sel)}).focus()`);
    await driver.key('Enter');
}

const { base: BASE, close: closeVite } = await serve();
let driver;
try {
    driver = await Driver.launch({ headless: process.env.HEADED !== '1', args: ['--window-size=1280,900'] });
    await driver.boot(`${BASE}?home`);
    await driver.openPage('parts/lean-intro', { listed: true, timeout: 30000 });

    const body = await driver.eval(`document.body.textContent ?? ''`);
    check('the lesson renders its opening and turn', body.includes('Lean for programmers') && body.includes('propositions are types'), body.slice(0, 240));
    check('the honest twist renders', body.includes('The honest twist') && body.includes('classical Metamath'), body.slice(0, 240));

    const cards = await driver.eval(`JSON.parse(JSON.stringify(__lit.cards.map((c) => ({
        id: c.id, kind: c.kind, text: c.text, hidden: !!c.hidden, script: c.script ?? '', props: c.props ?? {},
    }))))`);
    const proofs = cards.filter((c) => c.kind === 'proof');
    check('two hidden proof cards are page data', proofs.length === 2 && proofs.every((c) => c.hidden), js(proofs.map((c) => c.props)));
    check(
        'the manifests name the lesson claims and theorems',
        proofs.some((c) => c.props['proof.claim'] === 'lean-intro.identity' && c.props['proof.theorem'] === 'id1') &&
            proofs.some((c) => c.props['proof.claim'] === 'lean-intro.modus-ponens' && c.props['proof.theorem'] === 'use-mp') &&
            proofs.every((c) => /^[0-9a-f]{64}$/.test(c.props['proof.sha256'] ?? '')),
        js(proofs.map((c) => c.props)),
    );
    check('restore copies ride as demonstration properties', proofs.every((c) => c.props['leanintro.original'] === c.text), js(proofs.map((c) => [c.text.length, c.props['leanintro.original']?.length])));
    const proofDom = await driver.eval(`__lit.cards.filter((c) => c.kind === 'proof').map((c) => !!document.querySelector('.card[data-card-id="' + c.id + '"]'))`);
    check('the artifacts do not paint on the sheet', proofDom.every((x) => x === false), js(proofDom));
    check('a visible display copy shows the metamath', cards.some((c) => c.kind === 'markdown' && c.text.includes('id1 $p |- ( ph -> ph )')), 'no markdown card contains id1');
    check('the wiring card is hidden', cards.some((c) => c.kind === 'code' && c.hidden && c.text.includes('use "hypercard-kit"')), js(cards.filter((c) => c.kind === 'code')));
    const buttons = cards.filter((c) => c.kind === 'button');
    check(
        'the two tamper buttons carry scripts',
        buttons.some((c) => c.text === 'tamper one byte' && c.script.includes('page::splice')) && buttons.some((c) => c.text === 'restore exact bytes' && c.script.includes('page::write')),
        js(buttons.map((c) => [c.text, c.script.length])),
    );

    const status = await driver.settle(`window.__lit.proofs.status`, 'verified', { timeout: 10000 });
    check('the browser verifies both embedded proofs', status === 'verified', `status ${status}`);
    const claims = await driver.eval(`JSON.parse(JSON.stringify(window.__lit.proofs.claims))`);
    check(
        'the verdicts name both lesson claims',
        claims.length === 2 && claims.every((c) => c.ok) && claims.some((c) => c.claim === 'lean-intro.identity' && c.theorem === 'id1') && claims.some((c) => c.claim === 'lean-intro.modus-ponens' && c.theorem === 'use-mp'),
        js(claims),
    );
    const chip = await driver.eval(`document.querySelector('.proofbadge')?.textContent ?? ''`);
    check('page chrome shows two verified claims', /2 proof claims verified in this browser/.test(chip), chip);
    await shot(driver, '/tmp/lean-intro-verified.png');

    await pressButton(driver, 'tamper one byte');
    const tampered = await driver.settle(`window.__lit.proofs.status`, 'failed', { timeout: 10000 });
    check('the page button tamper fails verification', tampered === 'failed', `status ${tampered}`);
    const badClaims = await driver.eval(`JSON.parse(JSON.stringify(window.__lit.proofs.claims))`);
    const badIdentity = badClaims.find((c) => c.claim === 'lean-intro.identity');
    check('the identity failure explains the hash mismatch', /hash mismatch/.test(badIdentity?.detail ?? ''), js(badClaims));
    check('the second proof still verifies', badClaims.some((c) => c.claim === 'lean-intro.modus-ponens' && c.ok), js(badClaims));
    await shot(driver, '/tmp/lean-intro-tampered.png');

    await pressButton(driver, 'restore exact bytes');
    const restored = await driver.settle(`window.__lit.proofs.status`, 'verified', { timeout: 10000 });
    check('the restore button puts back bytes that verify', restored === 'verified', `status ${restored}`);
    await shot(driver, '/tmp/lean-intro-restored.png');

    console.log(`leanintro: ${passed} passed, ${failed} failed`);
    if (failed) process.exitCode = 1;
} finally {
    // Browser.close sometimes leaves no response while Chrome is already
    // exiting. Do not let cleanup hold the build lock after the evidence
    // has been collected.
    if (driver) {
        await Promise.race([
            driver.close(),
            new Promise((resolve) => {
                const t = setTimeout(resolve, 1500);
                t.unref?.();
            }),
        ]);
    }
    closeVite();
}
process.exit(failed ? 1 : 0);
