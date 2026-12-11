// Interactive Deferred-Server Cost Modeler for /economics.
// Strict CSP safe (external same-origin script, zero inline eval).
(function () {
    var PRESETS = {
        solo: { seats: 1, localShare: 100, storageGb: 5, vcpuHrs: 0, gpuHrs: 0, emailK: 0, dids: 0, pstnMins: 0, proEnabled: false },
        studio: { seats: 15, localShare: 80, storageGb: 150, vcpuHrs: 40, gpuHrs: 4, emailK: 10, dids: 2, pstnMins: 300, proEnabled: true },
        org: { seats: 50, localShare: 75, storageGb: 500, vcpuHrs: 150, gpuHrs: 15, emailK: 50, dids: 5, pstnMins: 1200, proEnabled: true },
        enterprise: { seats: 250, localShare: 70, storageGb: 2500, vcpuHrs: 800, gpuHrs: 60, emailK: 250, dids: 20, pstnMins: 6000, proEnabled: true },
    };

    var RATES = {
        proSeat: 6.0,
        freeStorageGb: 10,
        margin: 0.2,
        storageWholesale: 0.015,
        vcpuWholesale: 0.03,
        gpuWholesale: 0.55,
        emailKWholesale: 0.1,
        didWholesale: 1.15,
        pstnMinWholesale: 0.01,
    };

    function fmtMoney(n) {
        if (!isFinite(n) || n < 0) n = 0;
        if (n >= 1000) {
            return '$' + Math.round(n).toLocaleString('en-US');
        }
        return '$' + n.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
    }

    function fmtExact(n) {
        if (!isFinite(n) || n < 0) n = 0;
        return '$' + n.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
    }

    function clamp(v, lo, hi) {
        var n = Number(v);
        if (!isFinite(n)) return lo;
        return Math.max(lo, Math.min(hi, n));
    }

    function initModeler(root) {
        var fields = ['seats', 'localShare', 'storageGb', 'vcpuHrs', 'gpuHrs', 'emailK', 'dids', 'pstnMins'];
        var ranges = {};
        var nums = {};
        fields.forEach(function (k) {
            ranges[k] = root.querySelector('[data-ec-range="' + k + '"]');
            nums[k] = root.querySelector('[data-ec-num="' + k + '"]');
        });
        var proToggle = root.querySelector('[data-ec-pro]');
        var presetTabs = Array.prototype.slice.call(root.querySelectorAll('[data-ec-preset]'));

        var outLocalPct = root.querySelector('[data-ec-local-pct]');
        var outTierNote = root.querySelector('[data-ec-tier-note]');
        var outTotalMo = root.querySelector('[data-ec-total-mo]');
        var outPerSeat = root.querySelector('[data-ec-per-seat]');
        var outProBase = root.querySelector('[data-ec-pro-base]');
        var outWholesale = root.querySelector('[data-ec-wholesale]');
        var outMargin = root.querySelector('[data-ec-margin]');
        var outSaasTotal = root.querySelector('[data-ec-saas-total]');
        var outSavingsMo = root.querySelector('[data-ec-savings-mo]');
        var outSavingsYr = root.querySelector('[data-ec-savings-yr]');
        var outSavingsPct = root.querySelector('[data-ec-savings-pct]');
        var outBarTitle = root.querySelector('[data-ec-bar-desc]');

        // Line-item breakdowns
        var lineEls = {};
        ['storage', 'vcpu', 'gpu', 'email', 'dids', 'pstn'].forEach(function (k) {
            lineEls[k] = {
                w: root.querySelector('[data-ec-line-w="' + k + '"]'),
                b: root.querySelector('[data-ec-line-b="' + k + '"]'),
            };
        });

        // SVG comparison bar rects & labels
        var svgSaasTotal = root.querySelector('[data-ec-svg-saas-total]');
        var svgVanTotal = root.querySelector('[data-ec-svg-van-total]');
        var svgSaasSegs = {
            office: root.querySelector('[data-ec-seg="saas-office"]'),
            comms: root.querySelector('[data-ec-seg="saas-comms"]'),
            storage: root.querySelector('[data-ec-seg="saas-storage"]'),
            ops: root.querySelector('[data-ec-seg="saas-ops"]'),
        };
        var svgVanSegs = {
            pro: root.querySelector('[data-ec-seg="van-pro"]'),
            wholesale: root.querySelector('[data-ec-seg="van-wholesale"]'),
            margin: root.querySelector('[data-ec-seg="van-margin"]'),
        };

        var state = Object.assign({}, PRESETS.org);

        function syncInputsFromState() {
            fields.forEach(function (k) {
                if (ranges[k]) {
                    var rMax = Number(ranges[k].max);
                    ranges[k].value = String(Math.min(state[k], rMax));
                }
                if (nums[k]) nums[k].value = String(state[k]);
            });
            if (proToggle) proToggle.checked = !!state.proEnabled;
        }

        function setPresetActive(activeId) {
            presetTabs.forEach(function (btn) {
                var on = btn.dataset.ecPreset === activeId;
                btn.setAttribute('aria-pressed', on ? 'true' : 'false');
                btn.classList.toggle('is-active', on);
            });
        }

        function setSeg(el, x, w) {
            if (!el) return;
            var safeW = Math.max(0, w);
            el.setAttribute('x', x.toFixed(1));
            el.setAttribute('width', safeW.toFixed(1));
        }

        function render() {
            var seats = Math.round(clamp(state.seats, 1, 500));
            var localShare = Math.round(clamp(state.localShare, 20, 100));
            var storageGb = clamp(state.storageGb, 0, 10000);
            var vcpuHrs = clamp(state.vcpuHrs, 0, 10000);
            var gpuHrs = clamp(state.gpuHrs, 0, 2000);
            var emailK = clamp(state.emailK, 0, 5000);
            var dids = Math.round(clamp(state.dids, 0, 500));
            var pstnMins = Math.round(clamp(state.pstnMins, 0, 100000));

            var billableGb = Math.max(0, storageGb - RATES.freeStorageGb);
            var needsPro = billableGb > 0 || vcpuHrs > 0 || gpuHrs > 0 || emailK > 0 || dids > 0 || pstnMins > 0;
            var proActive = !!state.proEnabled || needsPro;

            var wStorage = billableGb * RATES.storageWholesale;
            var wVcpu = vcpuHrs * RATES.vcpuWholesale;
            var wGpu = gpuHrs * RATES.gpuWholesale;
            var wEmail = emailK * RATES.emailKWholesale;
            var wDids = dids * RATES.didWholesale;
            var wPstn = pstnMins * RATES.pstnMinWholesale;

            var wholesaleTotal = wStorage + wVcpu + wGpu + wEmail + wDids + wPstn;
            var marginTotal = wholesaleTotal * RATES.margin;
            var proBase = proActive ? seats * RATES.proSeat : 0;
            var vannevarTotal = proBase + wholesaleTotal + marginTotal;
            var perSeat = vannevarTotal / seats;

            // Traditional per-seat cloud SaaS comparison for the same seat count & workload
            var saasOffice = seats * 14.0; // Google Workspace Business Standard
            var saasComms = seats * (13.33 + 8.75); // Zoom Pro + Slack Pro
            var saasStorage = seats * 15.0; // Dropbox Business
            var saasMail = emailK > 0 ? 15.0 + emailK * 1.25 : 0;
            var saasTel = dids * 15.0 + pstnMins * 0.025;
            var saasCompute = (vcpuHrs > 0 || gpuHrs > 0 ? 89.0 : 0) + vcpuHrs * 0.08 + gpuHrs * 1.8;
            var saasOps = saasMail + saasTel + saasCompute;
            var saasTotal = saasOffice + saasComms + saasStorage + saasOps;

            var savingsMo = Math.max(0, saasTotal - vannevarTotal);
            var savingsYr = savingsMo * 12;
            var savingsPct = saasTotal > 0 ? Math.round((savingsMo / saasTotal) * 100) : 0;

            if (outLocalPct) outLocalPct.textContent = localShare + '% on your devices';
            if (outTierNote) {
                outTierNote.textContent = proActive
                    ? 'Pro tier active ($6/seat + wholesale x 1.20 for deferred cloud resources)'
                    : 'Free local-first tier ($0/mo: unlimited local sheets, P2P sync, inbound email & verified self-alerts)';
            }
            if (outTotalMo) outTotalMo.textContent = fmtExact(vannevarTotal) + ' / mo';
            if (outPerSeat) outPerSeat.textContent = fmtExact(perSeat) + ' per seat / mo';
            if (outProBase) outProBase.textContent = fmtExact(proBase);
            if (outWholesale) outWholesale.textContent = fmtExact(wholesaleTotal);
            if (outMargin) outMargin.textContent = fmtExact(marginTotal);
            if (outSaasTotal) outSaasTotal.textContent = fmtMoney(saasTotal) + ' / mo';
            if (outSavingsMo) outSavingsMo.textContent = fmtMoney(savingsMo) + ' / mo';
            if (outSavingsYr) outSavingsYr.textContent = fmtMoney(savingsYr) + ' / yr';
            if (outSavingsPct) outSavingsPct.textContent = savingsPct + '% lower';

            // Update itemized wholesale vs billed rows
            var items = {
                storage: wStorage,
                vcpu: wVcpu,
                gpu: wGpu,
                email: wEmail,
                dids: wDids,
                pstn: wPstn,
            };
            Object.keys(items).forEach(function (k) {
                var wVal = items[k];
                var bVal = wVal * (1 + RATES.margin);
                if (lineEls[k].w) lineEls[k].w.textContent = fmtExact(wVal);
                if (lineEls[k].b) lineEls[k].b.textContent = fmtExact(bVal);
            });

            // Update interactive SVG stacked comparison bar
            var barX = 12;
            var maxBarW = 436;
            var scaleDenom = Math.max(saasTotal, vannevarTotal, 1);

            var wSaasOffice = (saasOffice / scaleDenom) * maxBarW;
            var wSaasComms = (saasComms / scaleDenom) * maxBarW;
            var wSaasStorage = (saasStorage / scaleDenom) * maxBarW;
            var wSaasOps = (saasOps / scaleDenom) * maxBarW;

            var xCursor = barX;
            setSeg(svgSaasSegs.office, xCursor, wSaasOffice); xCursor += wSaasOffice;
            setSeg(svgSaasSegs.comms, xCursor, wSaasComms); xCursor += wSaasComms;
            setSeg(svgSaasSegs.storage, xCursor, wSaasStorage); xCursor += wSaasStorage;
            setSeg(svgSaasSegs.ops, xCursor, wSaasOps);

            var wVanPro = (proBase / scaleDenom) * maxBarW;
            var wVanWh = (wholesaleTotal / scaleDenom) * maxBarW;
            var wVanMg = (marginTotal / scaleDenom) * maxBarW;

            // Keep tiny non-zero slices visually legible without distorting zero
            if (vannevarTotal > 0 && wVanPro + wVanWh + wVanMg < 6) {
                wVanPro = Math.max(wVanPro, 4);
            }
            var vx = barX;
            setSeg(svgVanSegs.pro, vx, wVanPro); vx += wVanPro;
            setSeg(svgVanSegs.wholesale, vx, wVanWh); vx += wVanWh;
            setSeg(svgVanSegs.margin, vx, wVanMg);

            if (svgSaasTotal) svgSaasTotal.textContent = fmtMoney(saasTotal) + ' / mo';
            if (svgVanTotal) svgVanTotal.textContent = fmtExact(vannevarTotal) + ' / mo';
            if (outBarTitle) {
                outBarTitle.textContent =
                    'Traditional SaaS costs ' + fmtMoney(saasTotal) + ' per month compared to ' + fmtExact(vannevarTotal) + ' per month on Vannevar Memex, saving ' + savingsPct + ' percent.';
            }
        }

        fields.forEach(function (k) {
            if (ranges[k]) {
                ranges[k].addEventListener('input', function () {
                    state[k] = Number(ranges[k].value);
                    if (nums[k]) nums[k].value = String(state[k]);
                    if (k !== 'seats' && k !== 'localShare') {
                        var hasProLoad =
                            Math.max(0, state.storageGb - RATES.freeStorageGb) > 0 ||
                            state.vcpuHrs > 0 ||
                            state.gpuHrs > 0 ||
                            state.emailK > 0 ||
                            state.dids > 0 ||
                            state.pstnMins > 0;
                        if (hasProLoad) {
                            state.proEnabled = true;
                            if (proToggle) proToggle.checked = true;
                        }
                    }
                    setPresetActive('');
                    render();
                });
            }
            if (nums[k]) {
                nums[k].addEventListener('input', function () {
                    var min = Number(nums[k].min || 0);
                    var max = Number(nums[k].max || 100000);
                    state[k] = clamp(nums[k].value, min, max);
                    if (ranges[k]) ranges[k].value = String(Math.min(state[k], Number(ranges[k].max)));
                    if (k !== 'seats' && k !== 'localShare' && state[k] > 0) {
                        var hasProLoad =
                            Math.max(0, state.storageGb - RATES.freeStorageGb) > 0 ||
                            state.vcpuHrs > 0 ||
                            state.gpuHrs > 0 ||
                            state.emailK > 0 ||
                            state.dids > 0 ||
                            state.pstnMins > 0;
                        if (hasProLoad) {
                            state.proEnabled = true;
                            if (proToggle) proToggle.checked = true;
                        }
                    }
                    setPresetActive('');
                    render();
                });
            }
        });

        if (proToggle) {
            proToggle.addEventListener('change', function () {
                state.proEnabled = proToggle.checked;
                if (!state.proEnabled) {
                    state.storageGb = Math.min(state.storageGb, RATES.freeStorageGb);
                    state.vcpuHrs = 0;
                    state.gpuHrs = 0;
                    state.emailK = 0;
                    state.dids = 0;
                    state.pstnMins = 0;
                    syncInputsFromState();
                }
                setPresetActive('');
                render();
            });
        }

        presetTabs.forEach(function (btn) {
            btn.addEventListener('click', function () {
                var id = btn.dataset.ecPreset;
                if (!PRESETS[id]) return;
                state = Object.assign({}, PRESETS[id]);
                syncInputsFromState();
                setPresetActive(id);
                render();
            });
        });

        syncInputsFromState();
        setPresetActive('org');
        render();
    }

    document.addEventListener('DOMContentLoaded', function () {
        document.querySelectorAll('[data-economics-modeler]').forEach(initModeler);
    });
})();
