// 🎨/gpu-commons-oom diagnostics: gpu_commons_probe.mjs plus a
// createTexture/getContext recorder injected before app boot. After the
// commons run, dump the allocations that explain the GPU-process peak —
// the probe's footprint alone cannot say whose GBs they were.
//
//   node e2e/gpu_commons_texprobe.mjs            — headed
//   HEADED=0 SAMPLES=20 node e2e/gpu_commons_texprobe.mjs
import { Driver } from './drive.js';
import { execFileSync, execFile } from 'node:child_process';
import { promisify } from 'node:util';

const execFileP = promisify(execFile);
const HEADED = process.env.HEADED !== '0';
const SAMPLES = Number(process.env.SAMPLES ?? 20);
const INTERVAL_MS = 1500;
const TRIP_GB = Number(process.env.TRIP_GB ?? 3);

const BASE = (process.env.LIT_BASE ?? 'http://127.0.0.1:5173').replace(/\/?$/, '/');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const INJECT = `(() => {
  window.__texlog = [];
  const rec = (kind, label, w, h, extra) => {
    try { window.__texlog.push({ t: performance.now() | 0, kind, label, w, h, extra: String(extra) }); } catch {}
  };
  if (window.GPUDevice) {
    const orig = GPUDevice.prototype.createTexture;
    GPUDevice.prototype.createTexture = function (desc) {
      try {
        const s = (desc && desc.size) || {};
        const w = s.width ?? (Array.isArray(s) ? s[0] : (typeof s === 'number' ? s : 0));
        const h = s.height ?? (Array.isArray(s) ? s[1] : 0);
        const d = s.depthOrArrayLayers ?? (Array.isArray(s) ? s[2] : 0);
        rec('tex', (desc && desc.label) || '', w, h * (d || 1), desc && desc.format);
      } catch {}
      return orig.call(this, desc);
    };
    const origBuf = GPUDevice.prototype.createBuffer;
    GPUDevice.prototype.createBuffer = function (desc) {
      try {
        rec('buf', (desc && desc.label) || '', 1, (desc && desc.size) || 0, desc && desc.usage);
      } catch {}
      return origBuf.call(this, desc);
    };
  }
  for (const P of [window.HTMLCanvasElement, window.OffscreenCanvas]) {
    if (!P || !P.prototype || !P.prototype.getContext) continue;
    const orig = P.prototype.getContext;
    P.prototype.getContext = function (type, opts) {
      const ctx = orig.call(this, type, opts);
      if (ctx) { try { rec('ctx', type, this.width, this.height, this.constructor.name); } catch {} }
      return ctx;
    };
  }
})()`;

function gpuPid(ppid) {
    try {
        const out = execFileSync('ps', ['-axo', 'pid,ppid,command'], { encoding: 'utf8' });
        for (const line of out.split('\n')) {
            const m = /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(line);
            if (m && Number(m[2]) === ppid && m[3].includes('--type=gpu-process')) return Number(m[1]);
        }
        return null;
    } catch {
        return null;
    }
}

async function footprintMB(pid) {
    try {
        const { stdout } = await execFileP('/usr/bin/footprint', ['-pid', String(pid)]);
        const m = /(\d[\d,]*)\s*(KB|MB|GB)/.exec(stdout);
        if (!m) return null;
        const n = Number(m[1].replace(/,/g, ''));
        return m[2] === 'GB' ? n * 1024 : m[2] === 'KB' ? n / 1024 : n;
    } catch {
        return null;
    }
}

async function measure(label, url) {
    const d = await Driver.launch({ headless: !HEADED, args: ['--window-size=1400,900'] });
    const rows = [];
    let tripped = false;
    try {
        await d.send('Page.addScriptToEvaluateOnNewDocument', { source: INJECT });
        await d.navigate(url);
        for (let i = 0; i < SAMPLES; i++) {
            const pid = gpuPid(d.proc.pid);
            const mb = pid ? await footprintMB(pid) : null;
            rows.push({ t: +(i * INTERVAL_MS / 1000).toFixed(1), mb: mb ? Math.round(mb) : null });
            if (mb && mb > TRIP_GB * 1024) {
                tripped = true;
                console.log(`[${label}] TRIP: GPU process ${mb.toFixed(0)} MB at t=${(i * INTERVAL_MS / 1000).toFixed(1)}s`);
                break;
            }
            await sleep(INTERVAL_MS);
        }
        const dump = await d.eval(`(() => {
          const L = window.__texlog || [];
          const by = {};
          for (const r of L) {
            const k = r.kind + '|' + r.label + '|' + r.w + 'x' + r.h + '|' + r.extra;
            by[k] = (by[k] || 0) + r.w * r.h;
          }
          const top = Object.entries(by).map(([k, v]) => [Math.round(v / 1e6), k])
            .sort((a, b) => b[0] - a[0]).slice(0, 40);
          const big = L.filter(r => r.w * r.h > 20e6)
            .map(r => [r.t, r.kind, r.label, r.w + 'x' + r.h, r.extra]);
          const tmax = L.reduce((m, r) => Math.max(m, r.t), 0);
          const late = L.filter(r => r.t > tmax - 2500)
            .map(r => [r.t, r.kind, r.label, r.w + 'x' + r.h, r.extra]);
          return { count: L.length, top, big, late };
        })()`).catch((e) => ({ error: String(e) }));
        return { peak: Math.max(0, ...rows.map((r) => r.mb ?? 0)), tripped, rows, dump };
    } finally {
        await d.close().catch(() => {});
    }
}

const commons = await measure('commons', `${BASE}#/@devon/commons`);
console.log(`[commons] peak ${commons.peak} MB over ${commons.rows.length} samples${commons.tripped ? ' (TRIPPED)' : ''}`);
for (const r of commons.rows) console.log(`  t=${r.t}s  ${r.mb ?? '?'} MB`);
if (commons.dump?.error) console.log('texlog eval failed:', commons.dump.error);
else if (commons.dump) {
    console.log(`texlog: ${commons.dump.count} records; top pixel-footprints (Mpx):`);
    for (const [mpx, k] of commons.dump.top ?? []) console.log(`  ${mpx}Mpx  ${k}`);
    console.log('big allocations (>20Mpx) in order:');
    for (const b of commons.dump.big ?? []) console.log(`  t=${b[0]}ms  ${b[1]} ${b[2]} ${b[3]} ${b[4]}`);
    console.log('late allocations (last 2.5s of log):');
    for (const b of commons.dump.late ?? []) console.log(`  t=${b[0]}ms  ${b[1]} ${b[2]} ${b[3]} ${b[4]}`);
}
