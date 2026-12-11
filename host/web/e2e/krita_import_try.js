// Krita brush import E2E: a .kpp parses through LinaKritaInspector, installs
// as a library brush, shows in the picker's Imported group, paints a
// stroke by name, forgets cleanly, and a reload re-hydrates it.
// Fixtures: synthesized RFC 2083 PNG + Krita preset XML fixtures —
// an auto_brush preset (procedural circle tip with PressureSize + PressureRotation),
// a 5.0 preset with an embedded brushes PNG resource (texture tip), and a
// colorsmudge preset.
// r[verify ink.brush-catalog]
import { zlibSync } from 'fflate';
import { Driver } from './drive.js';
import { serve } from './serve.js';

function synthKppB64(presetXml) {
    const sig = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
    const enc = new TextEncoder();
    const makeChunk = (type, data) => {
        const out = new Uint8Array(12 + data.length);
        const dv = new DataView(out.buffer);
        dv.setUint32(0, data.length, false);
        for (let i = 0; i < 4; i++) out[4 + i] = type.charCodeAt(i);
        out.set(data, 8);
        return out;
    };
    const key = enc.encode('preset');
    const comp = zlibSync(enc.encode(presetXml));
    const zData = new Uint8Array(key.length + 2 + comp.length);
    zData.set(key, 0);
    zData[key.length] = 0;
    zData[key.length + 1] = 0;
    zData.set(comp, key.length + 2);
    const ihdr = makeChunk('IHDR', new Uint8Array(13));
    const ztxt = makeChunk('zTXt', zData);
    const iend = makeChunk('IEND', new Uint8Array(0));
    const png = new Uint8Array(sig.length + ihdr.length + ztxt.length + iend.length);
    let o = 0;
    for (const part of [sig, ihdr, ztxt, iend]) {
        png.set(part, o);
        o += part.length;
    }
    return Buffer.from(png).toString('base64');
}

const TIP_1X1_PNG_B64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=';

const SOFT = synthKppB64(
    `<Preset version="5.0" paintopid="paintbrush" name="softbrush_30px">` +
        `<param name="brush_definition">&lt;Brush type="auto_brush" spacing="0.1"&gt;&lt;MaskGenerator diameter="30" hfade="0.5" ratio="1"/&gt;&lt;/Brush&gt;</param>` +
        `<param name="PressureSize">true</param>` +
        `<param name="SizeSensor">&lt;params id="pressure"/&gt;</param>` +
        `<param name="PressureRotation">true</param>` +
        `<param name="RotationSensor">&lt;params id="pressure"/&gt;</param>` +
    `</Preset>`,
);

const EMBED = synthKppB64(
    `<Preset version="5.0" paintopid="paintbrush" name="test-embedded-resources">` +
        `<param name="brush_definition">&lt;Brush type="gbr_brush" filename="soft_tip.png" spacing="0.12"/&gt;</param>` +
        `<resources><resource name="soft_tip" filename="soft_tip.png" type="brushes">${TIP_1X1_PNG_B64}</resource></resources>` +
    `</Preset>`,
);

const SMUDGE = synthKppB64(
    `<Preset version="5.0" paintopid="colorsmudge" name="defaultSmudge">` +
        `<param name="brush_definition">&lt;Brush type="auto_brush" spacing="0.08"&gt;&lt;MaskGenerator diameter="24" hfade="0.3" ratio="1"/&gt;&lt;/Brush&gt;</param>` +
        `<param name="PressureColorRate">true</param>` +
        `<param name="ColorRateValue">0.5</param>` +
        `<param name="PressureSmudgeRate">true</param>` +
        `<param name="SmudgeRateValue">0.7</param>` +
    `</Preset>`,
);

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const json = async (body) => JSON.parse(await d.eval(`(async () => JSON.stringify(await (async () => { ${body} })()))()`, true));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const fileOf = (b64, name) => `new File([Uint8Array.from(atob(${JSON.stringify(b64)}), c => c.charCodeAt(0))], ${JSON.stringify(name)})`;
const importFile = async (b64, name) =>
    json(`const k = await __lit.mod('kritakit'); const out = await k.importKrita(__lit.engine, ${fileOf(b64, name)}); return out.map(b => ({ id: b.id, name: b.name, tex: b.tex, yaml: b.yaml }))`);

try {
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await json(`localStorage.removeItem('nina:krita-brushes'); return 1`);
    await json(`await __lit.openPage('krita-import-e2e'); await new Promise(r => setTimeout(r, 1500)); __lit.tool = "draw"; return 1`);

    // 1. auto_brush preset: parses, installs, is loadable by name
    const soft = await importFile(SOFT, 'softbrush_30px.kpp');
    check('the .kpp imports one brush', soft.length === 1 && soft[0].name === 'softbrush_30px', JSON.stringify(soft));
    check('it is procedural (no texture)', soft[0]?.tex === null, JSON.stringify(soft));
    const lib = await json(`return (await __lit.engine.api.brushList()).map(b => b.name)`);
    check('the library lists it', lib.includes('softbrush_30px'), JSON.stringify(lib.slice(-4)));
    const loadErr = await json(`try { await __lit.engine.api.brushLoad({ name: 'softbrush_30px' }); return null } catch (e) { return String(e.message ?? e) }`);
    check('brushLoad resolves', loadErr === null, String(loadErr));

    // 1b. the synthesized graph wires the preset's real dynamics: this
    // fixture has PressureSize and PressureRotation on, so pressure
    // reaches paint.size and a scalar chain reaches the circle's
    // rotation_input.
    const softYaml = soft[0]?.yaml ?? '';
    check('pressure feeds the size chain', /pen_input\.pressure -> /.test(softYaml) && /-> paint\.size/.test(softYaml), softYaml.slice(0, 400));
    check('rotation lands on the tip', /-> circle\.rotation_input/.test(softYaml), 'no rotation_input wire');
    check('the standard knobs are exposed', /brush_settings\.stabilize/.test(softYaml) && /brush_settings\.size/.test(softYaml) && /paint\.opacity/.test(softYaml));

    // 2. a 5.0 preset with an embedded tip takes the texture path
    const emb = await importFile(EMBED, 'test-embedded-resources-5.0.kpp');
    check('the embedded-resources preset imports', emb.length === 1, JSON.stringify(emb));
    check('its tip registered as a texture', typeof emb[0]?.tex === 'string' && emb[0].tex.length > 0, JSON.stringify(emb));
    const embLoad = await json(`try { await __lit.engine.api.brushLoad({ name: ${JSON.stringify(emb[0]?.name ?? '?')} }); return null } catch (e) { return String(e.message ?? e) }`);
    check('the texture-tip brush loads', embLoad === null, String(embLoad));

    // 2b. a colorsmudge preset imports as a Move-law graph: a live
    // clone_source feeds the dab color, coverage rides tip x sampler,
    // and the ColorRate mix interpolates sample toward foreground.
    const smg = await importFile(SMUDGE, 'colorsmudge.kpp');
    check('the colorsmudge preset imports', smg.length === 1, JSON.stringify(smg.map((b) => b.name)));
    const smgYaml = smg[0]?.yaml ?? '';
    check('smudge samples the live canvas', /type: clone_source/.test(smgYaml) && /source: 1/.test(smgYaml) && /pen_input\.motion -> sampler\.motion/.test(smgYaml));
    check('smudge is a Move-law paint', /mode: 1/.test(smgYaml), 'no mode: 1');
    check('smudge coverage is wired', /-> paint\.coverage/.test(smgYaml) && /sampler\.coverage -> /.test(smgYaml));
    check('color rate mixes fg in', /type: mix_color/.test(smgYaml) && /sampler\.color -> mix\.a/.test(smgYaml) && /mix\.out -> stamp\.color/.test(smgYaml));
    const smgLoad = await json(`try { await __lit.engine.api.brushLoad({ name: ${JSON.stringify(smg[0]?.name ?? '?')} }); return null } catch (e) { return String(e.message ?? e) }`);
    check('the smudge graph compiles and loads', smgLoad === null, String(smgLoad));

    // 3. the picker shows the Imported group and the import row
    await d.eval(`document.querySelector('button[title^="pen —"]').click()`, true);
    const groups = await json(`return [...document.querySelectorAll('.brushlist .brushgroup')].map(g => g.textContent)`);
    check('an Imported group appears', groups.includes('Imported'), JSON.stringify(groups));
    const rows = await json(`return [...document.querySelectorAll('.brushlist [data-krita]')].map(b => b.title)`);
    check('all imports are listed', rows.includes('softbrush_30px') && rows.includes('test-embedded-resources') && rows.includes('defaultSmudge'), JSON.stringify(rows));
    check('the import row exists', await d.holds(`document.querySelector('.brushlist .importrow')`));
    await d.eval(`document.querySelector('.scrim')?.click()`, true);

    // 4. the imported brush paints: a stroke stores its name
    await json(`__lit.pen.set({ brush: 'softbrush_30px' }); return 1`);
    const at = await json(`const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]`);
    await d.stroke(Array.from({ length: 6 }, (_, i) => [at[0] - 40 + i * 14, at[1] + 30]));
    await new Promise((r) => setTimeout(r, 500));
    const st = await json(`const s = __lit.doc.strokes(); return s[s.length - 1] ?? null`);
    check('a stroke stores the imported brush', st?.brush === 'softbrush_30px', JSON.stringify({ brush: st?.brush }));

    // 5. persistence: the store holds both, a reload re-hydrates
    const stored = await json(`return JSON.parse(localStorage.getItem('nina:krita-brushes') ?? '[]').map(b => b.name)`);
    check('the store keeps all three brushes', stored.length === 3, JSON.stringify(stored));
    await d.send('Page.reload', {});
    await new Promise((r) => setTimeout(r, 3000));
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'reboot' });
    const relib = await json(`const k = await __lit.mod('kritakit'); await k.hydrateKrita(__lit.engine); return (await __lit.engine.api.brushList()).map(b => b.name)`);
    check('a reload restores the imports', relib.includes('softbrush_30px') && relib.includes('test-embedded-resources') && relib.includes('defaultSmudge'), JSON.stringify(relib.slice(-5)));
    const reload2 = await json(`try { await __lit.engine.api.brushLoad({ name: 'softbrush_30px' }); return null } catch (e) { return String(e.message ?? e) }`);
    check('the restored brush loads', reload2 === null, String(reload2));

    // 6. forget: the brush leaves the store and the library
    const id = soft[0].id;
    await json(`const k = await __lit.mod('kritakit'); await k.removeKrita(__lit.engine, ${JSON.stringify(id)}); return 1`);
    const after = await json(`return { store: JSON.parse(localStorage.getItem('nina:krita-brushes') ?? '[]').map(b => b.name), lib: (await __lit.engine.api.brushList()).map(b => b.name) }`);
    check('forget drops it from store and library', !after.store.includes('softbrush_30px') && !after.lib.includes('softbrush_30px'), JSON.stringify(after));
    const errs = await json(`return __lit.status || ''`);
    check('no engine error on the status line', !/error|failed/i.test(errs), errs);
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'krita import: all passed' : 'krita import: FAILED');
process.exit(ok ? 0 : 1);
