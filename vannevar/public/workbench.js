// Interactive Hero Workbench (direct manipulation on drawn shelf picture -> Lina code + #m.* prose + margin popovers),
// Interactive Persona Selector (connected tablist), and viewport-aware motion loops.
(function () {
    var reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)');
    var SVG_NS = 'http://www.w3.org/2000/svg';

    // 1. Live Direct-Manipulation Shelf Workbench
    function initWorkbench(root) {
        var svg = root.querySelector('[data-wb-svg]');
        var playBtn = root.querySelector('[data-wb-toggle]');
        if (!svg) return;

        var elCodeSpan = root.querySelector('[data-wb-code-span]');
        var elCodeInset = root.querySelector('[data-wb-code-inset]');
        var elCodeLoad = root.querySelector('[data-wb-code-load]');
        var elPopSpan = root.querySelector('[data-wb-pop-span]');
        var elPopLoad = root.querySelector('[data-wb-pop-load]');
        var elPopMoment = root.querySelector('[data-wb-pop-moment]');
        var elPopSag = root.querySelector('[data-wb-pop-sag]');
        var elPopCheck = root.querySelector('[data-wb-pop-check]');
        var elCheckRows = root.querySelectorAll('[data-wb-check-row]');
        var elProseSpan = root.querySelector('[data-wb-prose-span]');
        var elProseInset = root.querySelector('[data-wb-prose-inset]');
        var elProseLoad = root.querySelector('[data-wb-prose-load]');
        var elProseMoment = root.querySelector('[data-wb-prose-moment]');
        var elProseMargin = root.querySelector('[data-wb-prose-margin]');
        var elProseStatus = root.querySelector('[data-wb-prose-status]');

        // SVG drawing elements
        var elBeam = svg.querySelector('[data-wb-beam]');
        var elBoardFill = svg.querySelector('[data-wb-board-fill]');
        var elMomentArea = svg.querySelector('[data-wb-moment-area]');
        var elBooks = svg.querySelector('[data-wb-books]');
        var elLoadHit = svg.querySelector('[data-wb-load-hit]');
        var elLoadGrip = svg.querySelector('[data-wb-load-grip]');
        var elLoadTxt = svg.querySelector('[data-wb-load-txt]');
        var elPeakDot = svg.querySelector('[data-wb-peak-dot]');
        var elPeakBg = svg.querySelector('[data-wb-peak-bg]');
        var elPeakLabel = svg.querySelector('[data-wb-peak-label]');

        // Span calipers
        var elCalSpanL = svg.querySelector('[data-wb-cal-span-l]');
        var elCalSpanR = svg.querySelector('[data-wb-cal-span-r]');
        var elCalSpanBar = svg.querySelector('[data-wb-cal-span-bar]');
        var elCalSpanTxt = svg.querySelector('[data-wb-cal-span-txt]');

        // Inset calipers
        var elCalInBar = svg.querySelector('[data-wb-cal-in-bar]');
        var elCalInL = svg.querySelector('[data-wb-cal-in-l]');
        var elCalInR = svg.querySelector('[data-wb-cal-in-r]');
        var elCalInTxt = svg.querySelector('[data-wb-cal-in-txt]');

        // Bracket & shelf end handles
        var elBlHit = svg.querySelector('[data-wb-bl-hit]');
        var elBlShape = svg.querySelector('[data-wb-bl-shape]');
        var elBlKnob = svg.querySelector('[data-wb-bl-knob]');
        var elBlDots = svg.querySelector('[data-wb-bl-dots]');
        var elBrHit = svg.querySelector('[data-wb-br-hit]');
        var elBrShape = svg.querySelector('[data-wb-br-shape]');
        var elBrKnob = svg.querySelector('[data-wb-br-knob]');
        var elBrDots = svg.querySelector('[data-wb-br-dots]');
        var elSlHit = svg.querySelector('[data-wb-sl-hit]');
        var elSlKnob = svg.querySelector('[data-wb-sl-knob]');
        var elSlIcon = svg.querySelector('[data-wb-sl-icon]');
        var elSrHit = svg.querySelector('[data-wb-sr-hit]');
        var elSrKnob = svg.querySelector('[data-wb-sr-knob]');
        var elSrIcon = svg.querySelector('[data-wb-sr-icon]');

        var handles = Array.prototype.slice.call(svg.querySelectorAll('[data-wb-drag]'));

        // Physical state
        var state = {
            span: 2.40,   // m  [1.60 .. 3.20]
            inset: 0.25,  // m  [0.05 .. min(0.55, span * 0.34)]
            load: 180,    // kg/m [80 .. 320]
        };

        var G = 9.81;
        var LIMIT_NM = 1200;
        var CX = 340;
        var PX_PER_M = 185; // 3.20m -> 592px wide inside 680px viewBox
        var SHELF_Y = 136;
        var BOARD_H = 11;

        var BOOK_COLORS = [
            '#9f0f80', '#1d4ed8', '#0f766e', '#c2410c', '#4338ca',
            '#7d0563', '#2563eb', '#0d9488', '#b45309', '#6d28d9',
            '#be185d', '#1e40af', '#047857', '#c2410c', '#4f46e5',
        ];
        var BOOK_FACTORS = [0.88, 1.0, 0.78, 0.94, 0.84, 1.05, 0.90, 0.82, 0.98, 0.86, 1.02, 0.80, 0.95, 0.88, 0.92, 0.85, 0.99, 0.83, 0.93, 0.87];

        var playing = false;
        var userTouched = false;
        var dragging = null;
        var raf = 0;
        var startTs = 0;
        var inView = !('IntersectionObserver' in window);

        function clamp(v, lo, hi) {
            return Math.max(lo, Math.min(hi, v));
        }

        function maxInsetFor(sp) {
            return Math.min(0.55, Number((sp * 0.34).toFixed(2)));
        }

        // Deflection profile y(u) along normalized coordinate u in [-0.5, +0.5]
        function boardYAt(xPx, xL, xR, xBL, xBR, midDipPx, endLiftPx) {
            if (xPx >= xBL && xPx <= xBR) {
                var t = (xPx - xBL) / Math.max(1, xBR - xBL); // 0..1 between brackets
                var arch = 4 * t * (1 - t); // 0 at brackets, 1 at midspan
                return SHELF_Y + midDipPx * arch;
            }
            if (xPx < xBL) {
                var o = (xBL - xPx) / Math.max(1, xBL - xL); // 0 at bracket, 1 at left tip
                return SHELF_Y + endLiftPx * o * o;
            }
            var oR = (xPx - xBR) / Math.max(1, xR - xBR);
            return SHELF_Y + endLiftPx * oR * oR;
        }

        function renderBooks(xL, xR, xBL, xBR, midDipPx, endLiftPx, loadNorm) {
            if (!elBooks) return;
            var usableL = xL + 16;
            var usableR = xR - 16;
            var availW = Math.max(40, usableR - usableL);
            var bookW = 20;
            var gap = 2.5;
            var count = Math.max(4, Math.min(20, Math.floor(availW / (bookW + gap))));
            var totalW = count * bookW + (count - 1) * gap;
            var startX = CX - totalW / 2;
            var baseH = 18 + loadNorm * 44; // 18px .. 62px tall

            // Reuse each spine and stripe as the shelf moves.
            while (elBooks.childElementCount > count * 2) elBooks.lastChild.remove();

            for (var i = 0; i < count; i++) {
                var bx = startX + i * (bookW + gap);
                var bcx = bx + bookW / 2;
                var yBottom = boardYAt(bcx, xL, xR, xBL, xBR, midDipPx, endLiftPx) - 1;
                var bh = Math.round(baseH * BOOK_FACTORS[i % BOOK_FACTORS.length]);
                var by = yBottom - bh;

                var rect = elBooks.children[i * 2] || document.createElementNS(SVG_NS, 'rect');
                rect.setAttribute('x', bx.toFixed(1));
                rect.setAttribute('y', by.toFixed(1));
                rect.setAttribute('width', String(bookW));
                rect.setAttribute('height', bh.toFixed(1));
                rect.setAttribute('rx', '2.5');
                rect.setAttribute('fill', BOOK_COLORS[i % BOOK_COLORS.length]);
                rect.setAttribute('fill-opacity', '0.86');
                rect.setAttribute('stroke', 'var(--sheet)');
                rect.setAttribute('stroke-width', '1');
                if (!rect.parentNode) elBooks.appendChild(rect);

                // Subtle spine stripe
                var stripe = elBooks.children[i * 2 + 1] || document.createElementNS(SVG_NS, 'line');
                stripe.setAttribute('x1', (bx + 3.5).toFixed(1));
                stripe.setAttribute('x2', (bx + bookW - 3.5).toFixed(1));
                stripe.setAttribute('y1', (by + 6).toFixed(1));
                stripe.setAttribute('y2', (by + 6).toFixed(1));
                stripe.setAttribute('stroke', 'rgba(255,255,255,0.45)');
                stripe.setAttribute('stroke-width', '1.4');
                if (!stripe.parentNode) elBooks.appendChild(stripe);
            }

            var topY = Math.max(48, SHELF_Y - baseH - 12);
            if (elLoadGrip) elLoadGrip.setAttribute('transform', 'translate(' + CX + ',' + topY.toFixed(1) + ')');
            if (elLoadHit) {
                elLoadHit.setAttribute('x', (startX - 10).toFixed(1));
                elLoadHit.setAttribute('y', Math.max(36, topY - 18).toFixed(1));
                elLoadHit.setAttribute('width', (totalW + 20).toFixed(1));
                elLoadHit.setAttribute('height', Math.max(46, SHELF_Y - topY + 24).toFixed(1));
            }
        }

        function render() {
            state.span = clamp(state.span, 1.60, 3.20);
            state.inset = clamp(state.inset, 0.05, maxInsetFor(state.span));
            state.load = clamp(state.load, 80, 320);

            var L = state.span;
            var a = state.inset;
            var c = Math.max(0.4, L - 2 * a); // clear span between brackets
            var w = state.load * G;           // N/m

            // Exact symmetric overhanging beam bending moments
            var mSup = (w * a * a) / 2;
            var mMid = (w * c * c) / 8 - mSup;
            var moment = Math.max(Math.abs(mSup), Math.abs(mMid));

            // Realistic pine 28mm x 240mm board sag scaling (mm)
            var sagMm = Math.max(0.3, (w * Math.pow(c, 4)) / (18000000) * 1000 * 0.42);
            var marginNm = LIMIT_NM - moment;
            var marginPct = Math.round((marginNm / LIMIT_NM) * 100);
            var ok = moment < LIMIT_NM;

            var spanText = L.toFixed(2) + ' m';
            var insetText = a.toFixed(2) + ' m';
            var loadText = Math.round(state.load) + ' kg/m';
            var momentText = Math.round(moment).toLocaleString('en-US') + ' N·m';
            var sagText = sagMm.toFixed(1) + ' mm';

            // 1. Update Lina code tokens & margin popovers
            if (elCodeSpan) elCodeSpan.textContent = L.toFixed(2);
            if (elCodeInset) elCodeInset.textContent = a.toFixed(2);
            if (elCodeLoad) elCodeLoad.textContent = String(Math.round(state.load));
            if (elPopSpan) elPopSpan.textContent = '= ' + spanText + ' / ' + insetText;
            if (elPopLoad) elPopLoad.textContent = '= ' + loadText;
            if (elPopMoment) elPopMoment.textContent = '= ' + momentText;
            if (elPopSag) elPopSag.textContent = '= ' + sagText;
            if (elPopCheck) {
                elPopCheck.textContent = ok
                    ? 'passed (+' + Math.round(marginNm) + ' N·m)'
                    : 'exceeded by ' + Math.round(Math.abs(marginNm)) + ' N·m';
            }
            elCheckRows.forEach(function (row) {
                row.dataset.state = ok ? 'ok' : 'warn';
            });

            // 2. Update #m.* prose tokens
            if (elProseSpan) elProseSpan.textContent = spanText;
            if (elProseInset) elProseInset.textContent = insetText;
            if (elProseLoad) elProseLoad.textContent = loadText;
            if (elProseMoment) elProseMoment.textContent = momentText;
            if (elProseMargin) {
                elProseMargin.textContent = ok ? marginPct + '% reserve' : Math.abs(marginPct) + '% over limit';
                elProseMargin.dataset.state = ok ? 'ok' : 'warn';
            }
            if (elProseStatus) {
                elProseStatus.textContent = ok ? 'holds safely' : 'exceeds limit — pull brackets inward';
                elProseStatus.dataset.state = ok ? 'ok' : 'warn';
            }

            // 3. Update Drawn Shelf Picture coordinates
            var halfW = (L * PX_PER_M) / 2;
            var xL = CX - halfW;
            var xR = CX + halfW;
            var insetPx = a * PX_PER_M;
            var xBL = xL + insetPx;
            var xBR = xR - insetPx;

            var loadNorm = (state.load - 80) / (320 - 80);
            var midDipPx = clamp(mMid > 0 ? (mMid / 1200) * 18 : -4, -5, 28);
            var endLiftPx = clamp((mSup / 1200) * 14 - (mMid > 0 ? 2 : 0), -4, 14);

            // Sample smooth board top & bottom polygon path
            var ptsTop = [];
            var ptsBot = [];
            var steps = 40;
            for (var s = 0; s <= steps; s++) {
                var px = xL + (xR - xL) * (s / steps);
                var py = boardYAt(px, xL, xR, xBL, xBR, midDipPx, endLiftPx);
                ptsTop.push(px.toFixed(1) + ',' + py.toFixed(1));
                ptsBot.unshift(px.toFixed(1) + ',' + (py + BOARD_H).toFixed(1));
            }
            var boardPath = 'M ' + ptsTop[0] + ' L ' + ptsTop.slice(1).join(' L ') + ' L ' + ptsBot.join(' L ') + ' Z';
            if (elBoardFill) elBoardFill.setAttribute('d', boardPath);

            // Deflection centerline curve between brackets + shading
            var midCtrlY = SHELF_Y + BOARD_H + midDipPx * 2;
            var curveD = 'M ' + xBL.toFixed(1) + ' ' + (SHELF_Y + BOARD_H) +
                ' Q ' + CX + ' ' + midCtrlY.toFixed(1) + ' ' + xBR.toFixed(1) + ' ' + (SHELF_Y + BOARD_H);
            if (elBeam) {
                elBeam.setAttribute('d', curveD);
                elBeam.setAttribute('stroke', ok ? 'var(--cobalt)' : 'var(--amber)');
            }
            if (elMomentArea) {
                elMomentArea.setAttribute('d', curveD + ' L ' + xBR.toFixed(1) + ' ' + (SHELF_Y + BOARD_H) + ' L ' + xBL.toFixed(1) + ' ' + (SHELF_Y + BOARD_H) + ' Z');
                elMomentArea.setAttribute('fill', ok ? 'var(--cobalt-soft)' : 'var(--amber-soft)');
            }

            // Peak dot & badge
            var midY = SHELF_Y + BOARD_H + midDipPx;
            if (elPeakDot) {
                elPeakDot.setAttribute('cy', midY.toFixed(1));
                elPeakDot.setAttribute('fill', ok ? 'var(--emerald)' : 'var(--amber)');
            }
            var badgeY = Math.min(182, Math.max(158, midY + 12));
            if (elPeakBg) {
                elPeakBg.setAttribute('y', badgeY.toFixed(1));
                elPeakBg.dataset.state = ok ? 'ok' : 'warn';
            }
            if (elPeakLabel) {
                elPeakLabel.setAttribute('y', (badgeY + 16).toFixed(1));
                elPeakLabel.textContent = momentText + ' · ' + sagText + ' sag';
            }

            // Books & load pill
            renderBooks(xL, xR, xBL, xBR, midDipPx, endLiftPx, loadNorm);
            if (elLoadTxt) elLoadTxt.textContent = loadText;

            // Top span caliper
            if (elCalSpanL) { elCalSpanL.setAttribute('x1', xL.toFixed(1)); elCalSpanL.setAttribute('x2', xL.toFixed(1)); }
            if (elCalSpanR) { elCalSpanR.setAttribute('x1', xR.toFixed(1)); elCalSpanR.setAttribute('x2', xR.toFixed(1)); }
            if (elCalSpanBar) { elCalSpanBar.setAttribute('x1', xL.toFixed(1)); elCalSpanBar.setAttribute('x2', xR.toFixed(1)); }
            if (elCalSpanTxt) elCalSpanTxt.textContent = 'span ' + spanText;

            // Wall brackets (left & right)
            var bTop = SHELF_Y + BOARD_H;
            var bBot = bTop + 31;
            var bKnobY = bTop + 21;
            if (elBlShape) elBlShape.setAttribute('d', 'M' + xBL.toFixed(1) + ',' + bTop + ' L' + (xBL - 13).toFixed(1) + ',' + bBot + ' L' + (xBL + 13).toFixed(1) + ',' + bBot + ' Z');
            if (elBlKnob) { elBlKnob.setAttribute('cx', xBL.toFixed(1)); elBlKnob.setAttribute('cy', String(bKnobY)); }
            if (elBlDots) {
                elBlDots.children[0].setAttribute('cx', (xBL - 3).toFixed(1));
                elBlDots.children[0].setAttribute('cy', String(bKnobY));
                elBlDots.children[1].setAttribute('cx', (xBL + 3).toFixed(1));
                elBlDots.children[1].setAttribute('cy', String(bKnobY));
            }
            if (elBlHit) elBlHit.setAttribute('x', (xBL - 26).toFixed(1));

            if (elBrShape) elBrShape.setAttribute('d', 'M' + xBR.toFixed(1) + ',' + bTop + ' L' + (xBR - 13).toFixed(1) + ',' + bBot + ' L' + (xBR + 13).toFixed(1) + ',' + bBot + ' Z');
            if (elBrKnob) { elBrKnob.setAttribute('cx', xBR.toFixed(1)); elBrKnob.setAttribute('cy', String(bKnobY)); }
            if (elBrDots) {
                elBrDots.children[0].setAttribute('cx', (xBR - 3).toFixed(1));
                elBrDots.children[0].setAttribute('cy', String(bKnobY));
                elBrDots.children[1].setAttribute('cx', (xBR + 3).toFixed(1));
                elBrDots.children[1].setAttribute('cy', String(bKnobY));
            }
            if (elBrHit) elBrHit.setAttribute('x', (xBR - 26).toFixed(1));

            // Inset caliper (under left overhang)
            if (elCalInBar) { elCalInBar.setAttribute('x1', xL.toFixed(1)); elCalInBar.setAttribute('x2', xBL.toFixed(1)); }
            if (elCalInL) { elCalInL.setAttribute('x1', xL.toFixed(1)); elCalInL.setAttribute('x2', xL.toFixed(1)); }
            if (elCalInR) { elCalInR.setAttribute('x1', xBL.toFixed(1)); elCalInR.setAttribute('x2', xBL.toFixed(1)); }
            if (elCalInTxt) {
                elCalInTxt.setAttribute('x', Math.max(60, (xL + xBL) / 2).toFixed(1));
                elCalInTxt.textContent = 'inset ' + insetText;
            }

            // Left & right shelf end-cap span handles
            var tipY = boardYAt(xL, xL, xR, xBL, xBR, midDipPx, endLiftPx) + BOARD_H / 2;
            if (elSlKnob) { elSlKnob.setAttribute('x', (xL - 8).toFixed(1)); elSlKnob.setAttribute('y', (tipY - 14).toFixed(1)); }
            if (elSlIcon) elSlIcon.setAttribute('d', 'M' + (xL - 3).toFixed(1) + ',' + (tipY - 4).toFixed(1) + ' L' + (xL - 6).toFixed(1) + ',' + tipY.toFixed(1) + ' L' + (xL - 3).toFixed(1) + ',' + (tipY + 4).toFixed(1) + ' M' + (xL + 1).toFixed(1) + ',' + (tipY - 4).toFixed(1) + ' L' + (xL + 4).toFixed(1) + ',' + tipY.toFixed(1) + ' L' + (xL + 1).toFixed(1) + ',' + (tipY + 4).toFixed(1));
            if (elSlHit) { elSlHit.setAttribute('x', (xL - 20).toFixed(1)); elSlHit.setAttribute('y', (tipY - 22).toFixed(1)); }

            if (elSrKnob) { elSrKnob.setAttribute('x', (xR - 6).toFixed(1)); elSrKnob.setAttribute('y', (tipY - 14).toFixed(1)); }
            if (elSrIcon) elSrIcon.setAttribute('d', 'M' + (xR - 1).toFixed(1) + ',' + (tipY - 4).toFixed(1) + ' L' + (xR - 4).toFixed(1) + ',' + tipY.toFixed(1) + ' L' + (xR - 1).toFixed(1) + ',' + (tipY + 4).toFixed(1) + ' M' + (xR + 3).toFixed(1) + ',' + (tipY - 4).toFixed(1) + ' L' + (xR + 6).toFixed(1) + ',' + tipY.toFixed(1) + ' L' + (xR + 3).toFixed(1) + ',' + (tipY + 4).toFixed(1));
            if (elSrHit) { elSrHit.setAttribute('x', (xR - 18).toFixed(1)); elSrHit.setAttribute('y', (tipY - 22).toFixed(1)); }

            // Sync ARIA slider values on SVG handles
            handles.forEach(function (h) {
                var kind = h.dataset.wbDrag;
                if (kind === 'load') h.setAttribute('aria-valuenow', String(Math.round(state.load)));
                else if (kind === 'inset-l' || kind === 'inset-r') h.setAttribute('aria-valuenow', state.inset.toFixed(2));
                else h.setAttribute('aria-valuenow', state.span.toFixed(2));
            });
        }

        function clientToSvg(evt) {
            var rect = svg.getBoundingClientRect();
            return {
                x: ((evt.clientX - rect.left) / Math.max(1, rect.width)) * 680,
                y: ((evt.clientY - rect.top) / Math.max(1, rect.height)) * 218,
            };
        }

        function stopMotionOnInteract() {
            if (!userTouched || playing) {
                userTouched = true;
                playing = false;
                syncToggle();
                ensureLoop();
            }
        }

        function onPointerMove(e) {
            if (!dragging) return;
            var pt = clientToSvg(e);
            var kind = dragging.kind;
            if (kind === 'span-r') {
                var halfR = Math.max(80, pt.x - CX);
                state.span = clamp(Math.round(((halfR * 2) / PX_PER_M) * 50) / 50, 1.60, 3.20);
            } else if (kind === 'span-l') {
                var halfL = Math.max(80, CX - pt.x);
                state.span = clamp(Math.round(((halfL * 2) / PX_PER_M) * 50) / 50, 1.60, 3.20);
            } else if (kind === 'inset-l') {
                var xL = CX - (state.span * PX_PER_M) / 2;
                state.inset = clamp(Math.round(((pt.x - xL) / PX_PER_M) * 100) / 100, 0.05, maxInsetFor(state.span));
            } else if (kind === 'inset-r') {
                var xR = CX + (state.span * PX_PER_M) / 2;
                state.inset = clamp(Math.round(((xR - pt.x) / PX_PER_M) * 100) / 100, 0.05, maxInsetFor(state.span));
            } else if (kind === 'load') {
                // Drag up -> taller books -> heavier load; drag down -> lighter load
                var norm = clamp((SHELF_Y - 18 - pt.y) / 62, 0, 1);
                state.load = Math.round((80 + norm * 240) / 5) * 5;
            }
            render();
        }

        function onPointerUp() {
            if (!dragging) return;
            delete dragging.el.dataset.dragging;
            dragging = null;
        }

        window.addEventListener('pointermove', onPointerMove);
        window.addEventListener('pointerup', onPointerUp);
        window.addEventListener('pointercancel', onPointerUp);

        handles.forEach(function (h) {
            h.addEventListener('pointerdown', function (e) {
                e.preventDefault();
                stopMotionOnInteract();
                dragging = { el: h, kind: h.dataset.wbDrag };
                h.dataset.dragging = '1';
                onPointerMove(e);
            });

            h.addEventListener('keydown', function (e) {
                var kind = h.dataset.wbDrag;
                var handled = false;
                if (kind === 'load') {
                    if (e.key === 'ArrowUp' || e.key === 'ArrowRight') { state.load += 10; handled = true; }
                    else if (e.key === 'ArrowDown' || e.key === 'ArrowLeft') { state.load -= 10; handled = true; }
                } else if (kind === 'inset-l' || kind === 'inset-r') {
                    var dir = kind === 'inset-l' ? 1 : -1;
                    if (e.key === 'ArrowRight') { state.inset += 0.02 * dir; handled = true; }
                    else if (e.key === 'ArrowLeft') { state.inset -= 0.02 * dir; handled = true; }
                } else {
                    var sdir = kind === 'span-r' ? 1 : -1;
                    if (e.key === 'ArrowRight') { state.span += 0.04 * sdir; handled = true; }
                    else if (e.key === 'ArrowLeft') { state.span -= 0.04 * sdir; handled = true; }
                }
                if (handled) {
                    e.preventDefault();
                    stopMotionOnInteract();
                    render();
                }
            });
        });

        function syncToggle() {
            if (!playBtn) return;
            playBtn.setAttribute('aria-pressed', playing ? 'true' : 'false');
            playBtn.textContent = playing ? 'Pause motion' : 'Play motion';
        }

        function step(ts) {
            if (!playing || !inView || dragging) {
                raf = 0;
                return;
            }
            if (!startTs) startTs = ts;
            var phase = ((ts - startTs) % 9200) / 9200;
            var w1 = 0.5 - 0.5 * Math.cos(phase * Math.PI * 2);
            var w2 = 0.5 - 0.5 * Math.cos(phase * Math.PI * 4 + 0.9);
            // Smooth demo showing span stretching & brackets adjusting so check flips and recovers cleanly
            state.span = 1.95 + w1 * 1.05;
            state.inset = 0.14 + w2 * 0.24;
            state.load = 160 + w1 * 65;
            render();
            raf = requestAnimationFrame(step);
        }

        function ensureLoop() {
            var active = playing && inView && !document.hidden && !dragging;
            if (active && !raf) {
                startTs = 0;
                raf = requestAnimationFrame(step);
            } else if (!active && raf) {
                cancelAnimationFrame(raf);
                raf = 0;
            }
        }

        if (playBtn) {
            playBtn.addEventListener('click', function () {
                playing = !playing;
                syncToggle();
                ensureLoop();
            });
        }

        if ('IntersectionObserver' in window) {
            var io = new IntersectionObserver(function (entries) {
                entries.forEach(function (en) {
                    inView = en.isIntersecting;
                    ensureLoop();
                });
            });
            io.observe(root);
        }

        document.addEventListener('visibilitychange', ensureLoop);
        if (reduced && reduced.addEventListener) {
            reduced.addEventListener('change', function () {
                if (reduced.matches) {
                    playing = false;
                    syncToggle();
                    ensureLoop();
                }
            });
        }

        render();
        syncToggle();
        ensureLoop();
    }

    // 2. Interactive Persona Selector (accessible segmented tablist)
    function initPersonaSelector(root) {
        var tabs = Array.prototype.slice.call(root.querySelectorAll('[role="tab"][data-persona]'));
        var panels = Array.prototype.slice.call(root.querySelectorAll('[role="tabpanel"][data-persona-panel]'));
        if (!tabs.length || !panels.length) return;

        function activate(slug, focusTab) {
            tabs.forEach(function (tab) {
                var on = tab.dataset.persona === slug;
                tab.setAttribute('aria-selected', on ? 'true' : 'false');
                tab.tabIndex = on ? 0 : -1;
                if (on && focusTab) tab.focus();
            });
            panels.forEach(function (panel) {
                var on = panel.dataset.personaPanel === slug;
                panel.hidden = !on;
            });
            root.dataset.activePersona = slug;
        }

        tabs.forEach(function (tab, i) {
            tab.addEventListener('click', function () {
                activate(tab.dataset.persona, false);
            });
            tab.addEventListener('keydown', function (e) {
                var next = i;
                if (e.key === 'ArrowRight' || e.key === 'ArrowDown') next = (i + 1) % tabs.length;
                else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') next = (i - 1 + tabs.length) % tabs.length;
                else if (e.key === 'Home') next = 0;
                else if (e.key === 'End') next = tabs.length - 1;
                else return;
                e.preventDefault();
                activate(tabs[next].dataset.persona, true);
            });
        });
    }

    // 3. Interactive Demo Showcase (Artists / Teachers tabs with video sync)
    function initDemoShowcase(root) {
        var tabs = Array.prototype.slice.call(root.querySelectorAll('[role="tab"][data-demo-tab]'));
        var panels = Array.prototype.slice.call(root.querySelectorAll('[role="tabpanel"][data-demo-panel]'));
        if (!tabs.length || !panels.length) return;

        function activate(key, focusTab) {
            tabs.forEach(function (tab) {
                var on = tab.dataset.demoTab === key;
                tab.setAttribute('aria-selected', on ? 'true' : 'false');
                tab.tabIndex = on ? 0 : -1;
                if (on && focusTab) tab.focus();
            });
            panels.forEach(function (panel) {
                var on = panel.dataset.demoPanel === key;
                panel.hidden = !on;
                if (!on) panel.querySelectorAll('video').forEach(function (v) { v.pause(); });
            });
            root.dataset.activeDemo = key;
        }

        tabs.forEach(function (tab, i) {
            tab.addEventListener('click', function () {
                activate(tab.dataset.demoTab, false);
            });
            tab.addEventListener('keydown', function (e) {
                var next = i;
                if (e.key === 'ArrowRight' || e.key === 'ArrowDown') next = (i + 1) % tabs.length;
                else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') next = (i - 1 + tabs.length) % tabs.length;
                else if (e.key === 'Home') next = 0;
                else if (e.key === 'End') next = tabs.length - 1;
                else return;
                e.preventDefault();
                activate(tabs[next].dataset.demoTab, true);
            });
        });
    }

    // 4. Viewport-aware video loops
    function initLoops() {
        var vids = Array.prototype.slice.call(document.querySelectorAll('video[data-loop-clip]'));
        if (!vids.length) return;
        function sync(v) {
            var visible = !document.hidden && v.dataset.near === '1' && !v.closest('[hidden]');
            if (visible && v.dataset.poster && !v.poster) v.poster = v.dataset.poster;
            if (visible && !(reduced && reduced.matches)) {
                var p = v.play();
                if (p && p.catch) p.catch(function () {});
            } else {
                v.pause();
            }
        }
        if ('IntersectionObserver' in window) {
            var io = new IntersectionObserver(function (entries) {
                entries.forEach(function (en) {
                    en.target.dataset.near = en.isIntersecting ? '1' : '0';
                    sync(en.target);
                });
            });
            vids.forEach(function (v) { io.observe(v); });
        } else {
            vids.forEach(function (v) { v.dataset.near = '1'; sync(v); });
        }
        function syncAll() { vids.forEach(sync); }
        document.addEventListener('visibilitychange', syncAll);
        if (reduced && reduced.addEventListener) reduced.addEventListener('change', syncAll);
    }

    function initCopyControls() {
        document.querySelectorAll('[data-copy-btn]').forEach(function (btn) {
            var timer = 0;
            btn.addEventListener('click', function () {
                var targetSel = btn.getAttribute('data-copy-target');
                var text = btn.getAttribute('data-copy-text') || '';
                if (targetSel) {
                    var scope = btn.closest('[data-copy-scope]') || document;
                    var target = scope.querySelector(targetSel);
                    if (target) text = (target.textContent || '').trim();
                }
                if (!text) return;
                var orig = btn.getAttribute('data-orig-label') || btn.textContent;
                btn.setAttribute('data-orig-label', orig);

                function markCopied() {
                    btn.textContent = 'Copied';
                    btn.dataset.copied = 'true';
                    clearTimeout(timer);
                    timer = setTimeout(function () {
                        btn.textContent = orig;
                        delete btn.dataset.copied;
                    }, 1800);
                }

                if (navigator.clipboard && navigator.clipboard.writeText) {
                    navigator.clipboard.writeText(text).then(markCopied).catch(function () {
                        fallbackCopy(text);
                        markCopied();
                    });
                } else {
                    fallbackCopy(text);
                    markCopied();
                }
            });
        });

        document.querySelectorAll('[data-route-tabs]').forEach(function (group) {
            var tabs = Array.prototype.slice.call(group.querySelectorAll('[data-route-tab]'));
            var panels = Array.prototype.slice.call(group.querySelectorAll('[data-route-panel]'));
            function activate(key) {
                tabs.forEach(function (t) {
                    var on = t.getAttribute('data-route-tab') === key;
                    t.setAttribute('aria-selected', on ? 'true' : 'false');
                    t.tabIndex = on ? 0 : -1;
                });
                panels.forEach(function (p) {
                    var on = p.getAttribute('data-route-panel') === key;
                    if (on) p.removeAttribute('hidden');
                    else p.setAttribute('hidden', '');
                });
            }
            tabs.forEach(function (tab, idx) {
                tab.addEventListener('click', function () {
                    activate(tab.getAttribute('data-route-tab'));
                });
                tab.addEventListener('keydown', function (e) {
                    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
                        e.preventDefault();
                        var next = e.key === 'ArrowRight' ? (idx + 1) % tabs.length : (idx - 1 + tabs.length) % tabs.length;
                        tabs[next].focus();
                        activate(tabs[next].getAttribute('data-route-tab'));
                    }
                });
            });
        });
    }

    function fallbackCopy(text) {
        var ta = document.createElement('textarea');
        ta.value = text;
        ta.setAttribute('readonly', '');
        ta.style.position = 'fixed';
        ta.style.left = '-9999px';
        document.body.appendChild(ta);
        ta.select();
        try {
            document.execCommand('copy');
        } catch (_err) {}
        document.body.removeChild(ta);
    }

    // Load the editor and canvas code before their controls enter view.
    function whenNear(selector, load) {
        var target = document.querySelector(selector);
        if (!target) return;
        if (!('IntersectionObserver' in window)) return load();
        var observer = new IntersectionObserver(function (entries) {
            if (!entries[0].isIntersecting) return;
            observer.disconnect();
            load();
        }, { rootMargin: '480px 0px' });
        observer.observe(target);
    }

    document.addEventListener('DOMContentLoaded', function () {
        initCopyControls();
        whenNear('[data-diamond-stack]', function () { import('/diamond-stack.js'); });
        whenNear('[data-live-shader]', function () { import('/shader-demo.js'); });
        document.querySelectorAll('[data-memex-workbench]').forEach(initWorkbench);
        document.querySelectorAll('[data-persona-selector]').forEach(initPersonaSelector);
        document.querySelectorAll('[data-demo-showcase]').forEach(initDemoShowcase);
        initLoops();
    });
})();
