// Probe: a library visit under conn churn. `?chaos=kill` closes the
// host link mid-join and keeps killing it on an interval (wire.ts arms
// the fault from the URL, dev builds only). Before patient asks, a
// getnames answer that died with a swapped conn stalled the visit at
// 'waiting for the page list' forever, and every pending ask rejected
// on any link blip. Now asks replay on relink inside their deadline,
// so a churned visit must still land and render, not veil or lobby.
// LIT_PROBE_CHAOS overrides the spec; LIT_PROBE_BASE the origin.
import { Driver } from '../drive.js';

const BASE = process.env.LIT_PROBE_BASE ?? 'http://localhost:5174/';
const SPEC = process.env.LIT_PROBE_CHAOS ?? 'kill:4000,seed:7';

const d = await Driver.launch({ headless: true });
try {
    await d.navigate(`${BASE}?chaos=${encodeURIComponent(SPEC)}`);
    await d.waitForApp({ timeout: 120000 });
    // Watch link state, the run only means something if a kill fired.
    await d.eval(`window.__linkSawDown = false;
        setInterval(() => { const n = window.__lit?.network?.(); if (n && n.connected === false) window.__linkSawDown = true; }, 100)`);
    await d.waitFor('window.__lit?.network?.().connected === true', { timeout: 90000, label: 'first link' });
    // The catalog's getnames rides out each conn swap; the visit must
    // land inside a couple of kill cycles, not stall at the veil.
    await d.waitFor('location.hash.includes("welcome")', { timeout: 120000, label: 'landed on welcome' });
    await d.waitFor('document.body.innerText.includes("guided walk")', { timeout: 60000, label: 'welcome content rendered' });
    const sawDown = await d.eval('window.__linkSawDown');
    console.log(`chaos visit (${SPEC}): landed + rendered; link dropped mid-run: ${sawDown}`);
    if (!sawDown) console.warn('warn: no link drop observed — the churn may not have exercised anything');
} finally {
    await d.close().catch(() => {});
}
