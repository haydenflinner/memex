// Reading view (spec/chapters/07-app.typ): the desktop compact bar, the
// phone reader's one menu affordance, and the guided deliberate way into
// editing. Drives phone controls with real CDP touch input.
import { Driver } from './drive.js';
import { strict as assert } from 'node:assert';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const BASE = process.env.LIT_BASE || 'http://localhost:5173';
const vis = `((sel) => { const e = document.querySelector(sel); if (!e) return false; const r = e.getBoundingClientRect(); const c = getComputedStyle(e); return c.display !== 'none' && c.visibility !== 'hidden' && r.width > 0 && r.height > 0; })`;
const geom = `(() => Object.fromEntries([...document.querySelectorAll('.phonereaderbtn,.prrow,.prseg,.prclose,.peggo,.pegalt,.spcmenu.cmdmenu input,.spcmenu.cmdmenu .cmdrow')].filter((e) => { const r = e.getBoundingClientRect(); return r.width && r.height; }).map((e) => { const r = e.getBoundingClientRect(), c = getComputedStyle(e); return [e.className + '|' + e.textContent.trim().slice(0, 30), { w: r.width, h: r.height, font: parseFloat(c.fontSize) }]; })))()`;
const chromeState = `(() => {
    const v = ${vis};
    return {
        readbar: v('.readbar'), phonebtn: v('.phonereaderbtn'), menu: v('.phonemenu'), guide: v('.phoneeditguide'),
        flow: v('.cards.phoneflow'), title: v('.cards.phoneflow > .pagetitle'), rail: v('aside'), edge: v('.chromeedge'),
        add: v('.addcellbtn'), doors: v('.doors'), status: v('.canvas-wrap .status'), cmd: v('.spcmenu.cmdmenu'),
        read: !!document.querySelector('.shell.readmode'), mobileEdit: ['1','true'].includes(localStorage.getItem('literate:mobile-edit')), mode: __lit.mode, flowView: v('.cards.phoneflow') ? 'column' : 'sheet',
    };
})()`;

async function openWelcome(d) {
    await d.boot(BASE + '/');
    await d.openPage('welcome', { timeout: 90_000 });
    await sleep(500);
}

async function desktop() {
    const d = await Driver.launch({ reader: true });
    try {
        await openWelcome(d);
        let st = await d.eval(chromeState);
        assert.equal(st.readbar, true, 'desktop reading bar');
        assert.equal(st.phonebtn, false, 'no phone button on desktop');
        assert.equal(st.rail, false, 'no rail in the reader');
        assert.equal(await d.eval(`${vis}('.pgbtn')`), true, 'desktop pages button');
        assert.equal(await d.eval(`${vis}('.rb.edit')`), true, 'desktop edit button');

        await d.clickEl('.rb.edit');
        await sleep(400);
        st = await d.eval(chromeState);
        assert.equal((!st.read), true, 'desktop edit enters editing chrome');
        assert.equal(st.rail, true, 'desktop rail returns');

        await d.clickEl('.readbtn');
        await sleep(500);
        st = await d.eval(chromeState);
        assert.equal(st.read, true, 'desktop Read returns to the reader');
        assert.equal((!st.read), false, 'editing chrome hidden again');
        assert.equal(st.rail, false, 'rail hidden again');
    } finally {
        await d.close();
    }
}

async function phone() {
    const d = await Driver.launch({ reader: true });
    try {
        await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
        await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
        await openWelcome(d);
        await sleep(700);

        // r[verify app.phone.reader]
        let st = await d.eval(chromeState);
        assert.equal(st.read, true, 'phone opens in the reading view');
        assert.equal(st.flow, true, 'phone column reading layout');
        assert.equal(st.title, true, 'the page title stays in the phone column');
        assert.equal(st.readbar, false, 'no transplanted top reading bar');
        assert.equal(st.phonebtn, true, 'one floating affordance');
        assert.equal(st.rail, false, 'no desktop rail');
        assert.equal(st.edge, false, 'no edge tab into editing chrome');
        assert.equal(st.add, false, 'no add-card button');
        assert.equal(st.doors, false, 'no corner doors');
        const g0 = await d.eval(geom);
        const btn = Object.entries(g0).find(([k]) => k.startsWith('phonereaderbtn'))?.[1];
        assert.ok(btn && btn.w >= 52 && btn.h >= 52, `phone affordance clears 44px with margin (${btn?.w}×${btn?.h})`);

        await d.tapEl('.phonereaderbtn');
        await sleep(350);
        st = await d.eval(chromeState);
        assert.equal(st.menu, true, 'the one affordance opens the page menu');
        const gm = await d.eval(geom);
        for (const [name, r] of Object.entries(gm).filter(([k]) => k.startsWith('prrow') || k.startsWith('prseg') || k.startsWith('prclose'))) {
            assert.ok(r.h >= 52 && r.w >= 52, `${name} is a comfortable phone target (${r.w}×${r.h})`);
            assert.ok(r.font >= 16, `${name} text is readable (${r.font}px)`);
        }

        // Column/Sheet is in that menu and arrow keys work in its radio group.
        await d.tapQuery(`[...document.querySelectorAll('.prseg')].find((b) => b.dataset.view === 'sheet')`);
        await sleep(450);
        assert.equal((await d.eval(chromeState)).flowView, 'sheet', 'Sheet switch');
        await d.tapEl('.phonereaderbtn');
        await sleep(250);
        await d.eval(`document.querySelector('.prseg[data-view="sheet"]').focus()`);
        await d.key('ArrowLeft');
        await sleep(350);
        assert.equal((await d.eval(chromeState)).flowView, 'column', 'arrow key returns to the column');

        // r[verify app.phone.edit-guide]
        await d.tapEl('.phonereaderbtn');
        await sleep(250);
        await d.tapQuery(`[...document.querySelectorAll('.prrow')].find((b) => b.textContent.includes('Make changes'))`);
        await sleep(300);
        st = await d.eval(chromeState);
        assert.equal(st.guide, true, 'Make changes opens the guide first');
        assert.equal((!st.read), false, 'the first edit choice does not enter the editor');
        const gg = await d.eval(geom);
        for (const [name, r] of Object.entries(gg).filter(([k]) => k.startsWith('peg'))) {
            assert.ok(r.h >= 52 && r.font >= 16, `${name} is readable and comfortable (${r.w}×${r.h}, ${r.font}px)`);
        }
        await d.tapQuery(`[...document.querySelectorAll('.phoneeditguide button')].find((b) => b.textContent.includes('Keep reading'))`);
        await sleep(300);
        st = await d.eval(chromeState);
        assert.equal(st.read, true, 'Keep reading stays in the reader');
        assert.equal((!st.read), false, 'cancel did not open editing');

        // The command menu path is guided too, and the phone palette is touch-sized.
        await d.tapEl('.phonereaderbtn');
        await sleep(250);
        await d.tapQuery(`[...document.querySelectorAll('.prrow')].find((b) => b.textContent.includes('All commands'))`);
        await sleep(450);
        st = await d.eval(chromeState);
        assert.equal(st.cmd, true, 'All commands opens SPC');
        const gc = await d.eval(geom);
        for (const [name, r] of Object.entries(gc).filter(([k]) => k.startsWith('spcmenu.cmdmenu'))) {
            assert.ok(r.h >= 44, `${name} clears the comfortable target line (${r.h})`);
            assert.ok(r.font >= 15, `${name} is readable (${r.font}px)`);
        }
        await d.typeKeys('edit', { cps: 20 });
        await sleep(250);
        await d.tapQuery(`[...document.querySelectorAll('.cmdrow')].find((r) => r.textContent.includes('editing tools'))`);
        await sleep(350);
        st = await d.eval(chromeState);
        assert.equal(st.guide, true, 'SPC edit command opens the guide, not the editor');
        assert.equal((!st.read), false, 'SPC edit command did not transplant chrome');

        await d.tapQuery(`[...document.querySelectorAll('.phoneeditguide button')].find((b) => b.textContent.includes('Start editing'))`);
        await sleep(800);
        st = await d.eval(chromeState);
        assert.equal(st.guide, false, 'guide closes');
        assert.equal((!st.read), true, 'explicit Start editing enters editing chrome');
        assert.equal(st.mobileEdit, true, 'phone editing unlocks only then');
        assert.equal(st.edge, true, 'the phone editing rail return is present');
        assert.equal(st.add, true, 'the editing add-card button is present');

        await d.tapEl('.chromeedge');
        await sleep(350);
        await d.tapEl('.readbtn');
        await sleep(600);
        st = await d.eval(chromeState);
        assert.equal(st.read, true, 'Read returns from the guided editor');
        assert.equal(st.phonebtn, true, 'the reader affordance returns');
        assert.equal(st.readbar, false, 'still no desktop bar on the phone');
    } finally {
        await d.close();
    }
}

await desktop();
await phone();
console.log('readmode ok');
