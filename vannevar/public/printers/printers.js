// Printer scenarios: the model, its sliders, the hairline chart. Plain
// DOM and SVG, no dependencies. The model (MODEL, yearOf) is also read by
// scripts/printers-card.mjs, which draws the page's link card from it.
(() => {
  'use strict';
  const $ = (id) => document.getElementById(id);
  const SVG = 'http://www.w3.org/2000/svg';

  // Inputs. "measured" = tonight's figures; "estimate" = typical, not quoted.
  const MODEL = {
    pages: 7,          // sheets a day (measured)
    walk: 1.5,         // minutes, round trip across the house (measured: 1 to 2)
    perTrip: 1.4,      // sheets per retrieval trip (fits the measured ~1 hour a week of walking)
    value: 30,         // $ an hour, what a minute of his is worth (his choice)
    years: 3,          // years to spread a purchase over
    paper: 1.5,        // ¢ a sheet (estimate: a $7.50 ream of 500)
    // status quo: cartridge printer across the house
    ink: 12.5, tray: 150, cartPages: 170, swapMin: 3.5, loadMin: 1,
    // A: bottle printer in his room (already owned; the move took 20 min)
    bottle: 0.8, bottlePages: 4500, bottleMin: 5, priceA: 0, moveMin: 20,
    // B: used office laser
    priceB: 400, trays: 3, toner: 1.5, tonerPages: 10000, tonerMin: 5, repair: 60, movedB: false, duty: 5000,
    // C: print shop
    shop: 10, orders: 4, tripMin: 30,
  };

  // One year of each scenario: money ($), time (hours), refill events.
  function yearOf(m, pages) {
    const p = pages ?? m.pages, N = p * 365;
    const paper = (N * m.paper) / 100;
    const sq = (() => {
      const trips = N / m.perTrip, refills = N / m.tray, swaps = N / m.cartPages;
      const min = trips * m.walk + refills * (m.walk + m.loadMin) + swaps * (m.swapMin + m.walk);
      return { money: (N * m.ink) / 100 + paper, hours: min / 60, events: refills + swaps,
        parts: { walk: (trips * m.walk) / 60, refills, swaps } };
    })();
    const A = (() => {
      const refills = N / m.tray, bottles = N / m.bottlePages;
      const min = refills * m.loadMin + bottles * m.bottleMin;
      return { money: (N * m.bottle) / 100 + paper + m.priceA / m.years, hours: min / 60, events: refills + bottles,
        parts: { refills, bottles } };
    })();
    const B = (() => {
      const cap = 500 * m.trays, walk = m.movedB ? 0 : m.walk;
      const trips = m.movedB ? 0 : N / m.perTrip, refills = N / cap, toners = N / m.tonerPages;
      const min = trips * walk + refills * (walk + m.loadMin) + toners * (m.tonerMin + walk);
      return { money: (N * m.toner) / 100 + paper + m.priceB / m.years + m.repair, hours: min / 60, events: refills + toners,
        parts: { refills, toners, cap } };
    })();
    const C = (() => {
      const trips = m.orders * 12;
      return { money: (N * m.shop) / 100, hours: (trips * m.tripMin) / 60, events: trips, parts: { trips } };
    })();
    return { sq, A, B, C };
  }
  const total = (s, m) => s.money + s.hours * m.value;
  if (typeof window === 'undefined' || !document.getElementById('pr-root')) { if (typeof globalThis !== 'undefined') globalThis.__printersModel = { MODEL, yearOf, total }; return; }

  const m = { ...MODEL };
  const usd = (x) => (Math.abs(x) >= 1000 ? '$' + Math.round(x).toLocaleString('en-US') : '$' + x.toFixed(0));
  const hrs = (h) => (h < 1 ? `${Math.round(h * 60)} min` : `${h.toFixed(h < 10 ? 1 : 0)} h`);
  const ev = (e) => (e < 10 ? e.toFixed(1) : Math.round(e).toString());

  const SLIDERS = [
    ['pages', 'Sheets a day', 1, 60, 1, (v) => `${v}`],
    ['walk', 'Walk, round trip', 0.5, 4, 0.25, (v) => `${v} min`],
    ['perTrip', 'Sheets per trip to the printer', 1, 5, 0.1, (v) => `${v}`],
    ['value', 'Your time, per hour', 0, 150, 5, (v) => `$${v}`],
    ['ink', 'Cartridge ink, per page', 8, 20, 0.5, (v) => `${v}¢`],
    ['priceB', 'Used office laser, price', 100, 1500, 25, (v) => `$${v}`],
    ['trays', 'Its 500-sheet trays', 1, 4, 1, (v) => `${v} (${v * 500} sheets)`],
    ['shop', 'Print shop, per page', 6, 30, 1, (v) => `${v}¢`],
    ['orders', 'Shop trips a month', 1, 12, 1, (v) => `${v}`],
    ['tripMin', 'Shop trip, round trip', 5, 90, 5, (v) => `${v} min`],
  ];
  function sliders() {
    const box = $('pr-sliders');
    for (const [k, label, lo, hi, step, fmt] of SLIDERS) {
      const id = 'pr-s-' + k;
      const row = document.createElement('label');
      row.className = 'pr-slider';
      row.htmlFor = id;
      row.innerHTML = `<span class="pr-sl-name">${label}</span><input type="range" id="${id}" min="${lo}" max="${hi}" step="${step}" value="${m[k]}"><output id="${id}-o"></output>`;
      box.appendChild(row);
      const inp = row.querySelector('input');
      const out = row.querySelector('output');
      const upd = () => { m[k] = +inp.value; out.textContent = fmt(m[k]); render(); };
      inp.addEventListener('input', upd);
      out.textContent = fmt(m[k]);
    }
    $('pr-movedB').addEventListener('change', (e) => { m.movedB = e.target.checked; render(); });
    $('pr-reset').addEventListener('click', () => {
      Object.assign(m, MODEL);
      for (const [k, , , , , fmt] of SLIDERS) { $('pr-s-' + k).value = m[k]; $('pr-s-' + k + '-o').textContent = fmt(m[k]); }
      $('pr-movedB').checked = false;
      render();
    });
  }

  const NAMES = { sq: 'Status quo: cartridge printer across the house', A: 'A: bottle printer in your room', B: 'B: used office laser', C: 'C: print shop, everything' };
  function table(y) {
    const tb = $('pr-table');
    const base = total(y.sq, m);
    tb.textContent = '';
    for (const k of ['sq', 'A', 'B', 'C']) {
      const s = y[k], t = total(s, m);
      const tr = document.createElement('tr');
      tr.className = 'pr-row-' + k;
      const d = t - base;
      tr.innerHTML = `<th scope="row"><span class="pr-key pr-key-${k}"></span>${NAMES[k]}</th>` +
        `<td>${usd(s.money)}</td><td>${hrs(s.hours)}</td><td>${ev(s.events)}</td><td>${usd(t)}</td>` +
        `<td class="${k === 'sq' ? '' : d < 0 ? 'pr-good' : 'pr-bad'}">${k === 'sq' ? '—' : (d < 0 ? '−' : '+') + usd(Math.abs(d))}</td>`;
      tb.appendChild(tr);
    }
  }

  // the hairline chart: total cost a year (money + time at your rate) against sheets a day
  function chart() {
    const svg = $('pr-chart');
    svg.textContent = '';
    const W = 640, H = 340, x0 = 56, x1 = W - 14, y0 = 300, y1 = 23, PMAX = 60;
    const pts = { sq: [], A: [], B: [], C: [] };
    for (let p = 0; p <= PMAX; p += 0.5) {
      const y = yearOf(m, p);
      for (const k in pts) pts[k].push([p, total(y[k], m)]);
    }
    const ymax = Math.max(...Object.values(pts).flat().map((q) => q[1])) * 1.05 || 1;
    const X = (p) => x0 + (p / PMAX) * (x1 - x0), Y = (v) => y0 - (v / ymax) * (y0 - y1);
    const el = (tag, a) => { const e = document.createElementNS(SVG, tag); for (const k in a) e.setAttribute(k, a[k]); svg.appendChild(e); return e; };
    const step = niceStep(ymax / 5);
    for (let v = 0; v <= ymax; v += step) {
      el('line', { x1: x0, x2: x1, y1: Y(v), y2: Y(v), class: 'pr-grid' });
      el('text', { x: x0 - 6, y: Y(v) + 4, 'text-anchor': 'end', class: 'pr-ax' }).textContent = usd(v);
    }
    for (let p = 0; p <= PMAX; p += 10) {
      el('line', { x1: X(p), x2: X(p), y1: y0, y2: y0 + 4, class: 'pr-tick' });
      el('text', { x: X(p), y: y0 + 18, 'text-anchor': 'middle', class: 'pr-ax' }).textContent = p;
    }
    el('line', { x1: x0, x2: x1, y1: y0, y2: y0, class: 'pr-axis' });
    el('text', { x: x1, y: y0 + 34, 'text-anchor': 'end', class: 'pr-ax' }).textContent = 'sheets a day →';
    const markerX = X(m.pages), labelGap = 5;
    el('line', { x1: markerX, x2: markerX, y1: y1, y2: y0, class: 'pr-now' });
    const label = el('text', { x: markerX + labelGap, y: y1 - 12, class: 'pr-ax' });
    label.textContent = `you: ${m.pages}/day`;
    if (markerX + labelGap + label.getComputedTextLength() > x1) {
      label.setAttribute('x', markerX - labelGap);
      label.setAttribute('text-anchor', 'end');
    }
    for (const k of ['sq', 'A', 'B', 'C']) {
      el('path', { d: pts[k].map(([p, v], i) => `${i ? 'L' : 'M'}${X(p).toFixed(1)} ${Y(v).toFixed(1)}`).join(''), class: 'pr-line pr-line-' + k });
      const [lp, lv] = pts[k][pts[k].length - 1];
      el('text', { x: X(lp) - 4, y: Y(lv) - 6, 'text-anchor': 'end', class: 'pr-lab pr-lab-' + k }).textContent = k === 'sq' ? 'status quo' : k;
    }
    // crossings with the status quo
    const notes = [];
    for (const k of ['A', 'B', 'C']) {
      let prev = null;
      for (let i = 0; i < pts.sq.length; i++) {
        const d = pts[k][i][1] - pts.sq[i][1];
        if (prev !== null && prev !== 0 && d !== 0 && Math.sign(d) !== Math.sign(prev)) {
          const p = pts.sq[i][0];
          el('circle', { cx: X(p), cy: Y(pts.sq[i][1]), r: 3.5, class: 'pr-cross' });
          notes.push(`${k} ${d < 0 ? 'starts to beat' : 'stops beating'} the status quo near ${p} sheets a day`);
        }
        if (Math.abs(d) > 0.005) prev = d;
      }
    }
    $('pr-cross').textContent = notes.length ? notes.join('; ') + '.' : 'No crossings between 0 and 60 sheets a day at these settings.';
  }
  function niceStep(x) { const e = Math.pow(10, Math.floor(Math.log10(x))); const f = x / e; return (f < 1.5 ? 1 : f < 3.5 ? 2 : f < 7.5 ? 5 : 10) * e; }

  function render() {
    const y = yearOf(m);
    table(y);
    chart();
    const savedA = y.sq.hours - y.A.hours;
    $('pr-a').textContent = `${hrs(savedA)} a year back (${(savedA * 60 / 52).toFixed(0)} min a week), ${usd(y.sq.money - y.A.money)} a year less spent, ` +
      `and refills you see: ${ev(y.A.parts.refills)} tray refills a year from your chair, ${y.A.parts.bottles.toFixed(1)} bottle refills. ` +
      `The ${m.moveMin}-minute move paid for itself in ${Math.max(0.1, (m.moveMin / 60) / (savedA / 52)).toFixed(1)} weeks.`;
    const capDay = (m.pages * y.B.parts.cap) / m.tray, dutyDay = (m.duty * 12) / 365;
    $('pr-b').textContent = `${ev(y.B.parts.refills)} tray refills a year instead of ${ev(y.sq.parts.refills)}, ${y.B.parts.toners.toFixed(1)} toner swaps instead of ${ev(y.sq.parts.swaps)} cartridge swaps. ` +
      `Capacity reserve: the office could grow to about ${Math.round(capDay)} sheets a day before this machine needs paper as often as today's tray, ` +
      `and to about ${Math.round(dutyDay)} a day before it reaches a typical recommended volume for a used office laser (${m.duty.toLocaleString('en-US')} pages a month, an estimate: check the model's spec).`;
    const shopVsHome = y.C.money - y.sq.money;
    $('pr-c').textContent = `Sending every sheet to the shop: ${usd(y.C.money)} a year in prints (${shopVsHome >= 0 ? usd(shopVsHome) + ' more' : usd(-shopVsHome) + ' less'} than cartridge ink and paper) and ${hrs(y.C.hours)} of shop trips. ` +
      `At your pace the shop is a poor channel for the daily flow: a sheet you need this afternoon cannot wait a day.`;
    // xkcd 1205: five-year horizon
    const allowed = savedA * 5;
    $('pr-xkcd').textContent = `Scenario A saves about ${hrs(savedA)} a year. On xkcd 1205's five-year horizon, the analysis of A, this page included, may take up to ${hrs(allowed)} before it costs more than it saves.`;
  }

  sliders();
  render();
  window.__printers = { m, yearOf, total, render };
})();
