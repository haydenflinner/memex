// Vannevar Memex: Interactive Diamond vs. Stack of Wood visualization,
// Agent Install Route copy/tab controls, and Hero copy-prompt controls.
// Strictly WebGL2 fragment shader (zero WebGPU / zero compute shaders) with a
// crisp 2D Canvas crystalline fallback and prefers-reduced-motion support.
(function () {
  var reducedMQ = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)');
  function isReduced() {
    return !!(reducedMQ && reducedMQ.matches);
  }

  // ---------------------------------------------------------------------------
  // 1. Copy-to-clipboard & segmented route tabs (used in Hero + Diamond section)
  // ---------------------------------------------------------------------------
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

  // ---------------------------------------------------------------------------
  // 2. Fragile Stack of Wood (Interactive 2D Canvas Jenga Tower)
  // ---------------------------------------------------------------------------
  var WOOD_PLANKS = [
    { name: 'Hosting', note: 'Region configs, TLS renewals, cold starts, and lock-in', wood: '#7b583a', edge: '#5a3d24', offset: -4, tilt: -0.008 },
    { name: 'YAML Config', note: '1,400 lines of untyped indentation that fail only in CI', wood: '#8d6542', edge: '#65452a', offset: 9, tilt: 0.011 },
    { name: 'Postgres', note: 'Schema migrations drifting silently behind app deployments', wood: '#755336', edge: '#533922', offset: -11, tilt: -0.013 },
    { name: 'Redis', note: 'Cache invalidation races and stale keys across workers', wood: '#956b46', edge: '#6d4b2d', offset: 7, tilt: 0.01 },
    { name: 'ORM', note: 'Hidden N+1 queries and leaky abstractions over SQL', wood: '#825d3e', edge: '#5d4027', offset: -6, tilt: -0.015 },
    { name: 'REST / GraphQL Glue', note: 'Hand-maintained DTOs duplicated across client and server', wood: '#9d724c', edge: '#714f31', offset: 12, tilt: 0.018 },
    { name: 'Auth SaaS', note: 'Ambient bearer tokens and third-party billing gates', wood: '#7c5839', edge: '#593d25', offset: -14, tilt: -0.016 },
    { name: 'Cloud Sync', note: 'Last-write-wins overwrites when the laptop goes offline', wood: '#8f6743', edge: '#67472c', offset: 8, tilt: 0.02 },
    { name: 'Build Pipeline', note: 'Five bundlers, peer-dependency conflicts, and slow rebuilds', wood: '#a37851', edge: '#765334', offset: -9, tilt: -0.021 },
    { name: 'State Store', note: 'Manual store slices drifting from rendered components', wood: '#845e3e', edge: '#5f4128', offset: 14, tilt: 0.024 },
    { name: 'Frontend Framework', note: 'Hydration mismatches and biennial rewrite churn', wood: '#966c47', edge: '#6b4a2d', offset: -13, tilt: -0.026 },
    { name: 'PDF / OCR Scripts', note: 'Fragile regex extractors with zero source coordinates', wood: '#7f5b3c', edge: '#5a3e26', offset: 11, tilt: 0.03 },
    { name: 'BI & Notebooks', note: 'Out-of-order cells and screenshots that rot overnight', wood: '#9c714a', edge: '#704f31', offset: -10, tilt: -0.032 },
    { name: 'Slide Deck Tool', note: 'Manual charts pasted five minutes before the review', wood: '#aa7e56', edge: '#7d5939', offset: 15, tilt: 0.036 },
  ];

  function initWoodStack(root) {
    var canvas = root.querySelector('[data-stack-canvas]');
    if (!canvas) return;
    var ctx = canvas.getContext('2d');
    if (!ctx) return;

    var readoutTitle = root.querySelector('[data-stack-title]');
    var readoutNote = root.querySelector('[data-stack-note]');
    var nudgeBtn = root.querySelector('[data-stack-nudge]');
    var resetBtn = root.querySelector('[data-stack-reset]');

    var W = 480;
    var H = 430;
    var dpr = Math.min(window.devicePixelRatio || 1, 2);
    var hoverIdx = -1;
    var selectedIdx = 5;
    var toppled = false;
    var toppleTimer = 0;
    var time = 0;
    var inView = true;
    var raf = 0;
    var lastTs = 0;

    var planks = [];
    var motes = [];
    for (var m = 0; m < 22; m++) {
      motes.push({
        x: Math.random(),
        y: Math.random(),
        r: 0.8 + Math.random() * 1.4,
        vx: (Math.random() - 0.5) * 0.015,
        vy: -0.008 - Math.random() * 0.014,
        a: 0.14 + Math.random() * 0.25,
      });
    }

    function updateReadout(idx) {
      var item = WOOD_PLANKS[idx] || WOOD_PLANKS[5];
      if (readoutTitle) readoutTitle.textContent = item.name;
      if (readoutNote) readoutNote.textContent = item.note;
    }

    function buildPlanks() {
      toppled = false;
      toppleTimer = 0;
      planks = WOOD_PLANKS.map(function (spec, i) {
        return {
          spec: spec,
          i: i,
          x: 0,
          y: 0,
          vx: 0,
          vy: 0,
          angle: spec.tilt,
          va: 0,
          jut: 0,
          falling: false,
          pulled: false,
          seed: (i * 7919 + 131) % 997,
        };
      });
      layoutRestPlanks();
    }

    function layoutRestPlanks() {
      var baseY = H - 38;
      var plankH = Math.max(20, Math.min(24, Math.floor((H - 84) / WOOD_PLANKS.length)));
      var plankW = Math.min(W * 0.64, 278);
      for (var i = 0; i < planks.length; i++) {
        var p = planks[i];
        p.w = plankW - (i % 3 === 0 ? 10 : i % 3 === 1 ? 0 : 18);
        p.h = plankH - 1.5;
        p.restX = W * 0.5 + p.spec.offset * (W / 460);
        p.restY = baseY - (i + 0.5) * plankH;
        if (!p.falling) {
          p.x = p.restX;
          p.y = p.restY;
        }
      }
    }

    function resize() {
      var rect = canvas.getBoundingClientRect();
      if (rect.width < 10 || rect.height < 10) return;
      W = rect.width;
      H = rect.height;
      dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(W * dpr);
      canvas.height = Math.round(H * dpr);
      layoutRestPlanks();
      draw();
    }

    function triggerTopple(startIdx) {
      if (isReduced()) {
        selectedIdx = startIdx;
        updateReadout(startIdx);
        draw();
        return;
      }
      toppled = true;
      toppleTimer = 0;
      selectedIdx = startIdx;
      updateReadout(startIdx);
      var dir = startIdx % 2 === 0 ? 1 : -1;
      for (var i = 0; i < planks.length; i++) {
        var p = planks[i];
        if (i === startIdx) {
          p.falling = true;
          p.pulled = true;
          p.vx = dir * (220 + Math.random() * 60);
          p.vy = -40;
          p.va = dir * 1.8;
        } else if (i > startIdx) {
          var above = i - startIdx;
          p.falling = true;
          p.vx = -dir * (38 + above * 18) + (Math.random() - 0.5) * 45;
          p.vy = -25 - Math.random() * 35;
          p.va = (-dir * (1.2 + above * 0.35)) + (Math.random() - 0.5) * 1.4;
        }
      }
    }

    function stepPhysics(dt) {
      var swayAmp = isReduced() ? 0 : 1;
      time += dt;

      if (toppled) {
        toppleTimer += dt;
        var floorY = H - 24;
        for (var i = 0; i < planks.length; i++) {
          var p = planks[i];
          if (!p.falling) continue;
          p.vy += 860 * dt;
          p.x += p.vx * dt;
          p.y += p.vy * dt;
          p.angle += p.va * dt;
          if (p.y + p.h * 0.5 > floorY) {
            p.y = floorY - p.h * 0.5;
            p.vy = -p.vy * 0.24;
            p.vx *= 0.72;
            p.va *= 0.64;
            if (Math.abs(p.vy) < 16) p.vy = 0;
          }
          if (p.x < 16) {
            p.x = 16;
            p.vx = Math.abs(p.vx) * 0.4;
          } else if (p.x > W - 16) {
            p.x = W - 16;
            p.vx = -Math.abs(p.vx) * 0.4;
          }
        }
        if (toppleTimer > 3.2) {
          buildPlanks();
        }
      } else {
        for (var j = 0; j < planks.length; j++) {
          var q = planks[j];
          var heightFactor = (j / planks.length);
          var stressBoost = hoverIdx >= 0 && j >= hoverIdx ? 2.4 : 1.0;
          var sway = Math.sin(time * 1.65 + j * 0.32) * (1.2 + heightFactor * 5.2) * swayAmp * stressBoost;
          var microCreak = hoverIdx === j && swayAmp ? Math.sin(time * 34) * 1.1 : 0;
          var targetJut = hoverIdx === j ? (j % 2 === 0 ? 14 : -14) : 0;
          q.jut += (targetJut - q.jut) * Math.min(1, dt * 12);
          q.x = q.restX + sway + q.jut + microCreak;
          q.y = q.restY;
          q.angle = q.spec.tilt + Math.sin(time * 1.45 + j * 0.27) * (0.004 + heightFactor * 0.018) * swayAmp * stressBoost;
        }
      }

      if (swayAmp) {
        for (var k = 0; k < motes.length; k++) {
          var mt = motes[k];
          mt.x += mt.vx * dt;
          mt.y += mt.vy * dt;
          if (mt.y < 0) { mt.y = 1; mt.x = Math.random(); }
          if (mt.x < 0) mt.x = 1;
          if (mt.x > 1) mt.x = 0;
        }
      }
    }

    function drawPlank(p) {
      ctx.save();
      ctx.translate(p.x, p.y);
      ctx.rotate(p.angle);

      var hw = p.w * 0.5;
      var hh = p.h * 0.5;
      var active = p.i === hoverIdx || p.i === selectedIdx;

      // Drop shadow under each plank
      ctx.fillStyle = 'rgba(8, 3, 6, 0.45)';
      ctx.fillRect(-hw + 3, -hh + 4, p.w, p.h);

      // Timber body gradient
      var grad = ctx.createLinearGradient(-hw, -hh, hw, hh);
      grad.addColorStop(0, p.spec.wood);
      grad.addColorStop(0.55, p.spec.wood);
      grad.addColorStop(1, p.spec.edge);
      ctx.fillStyle = grad;

      // Slightly chipped wooden plank polygon
      var chip = (p.seed % 4) + 1.5;
      ctx.beginPath();
      ctx.moveTo(-hw + chip, -hh);
      ctx.lineTo(hw - 1.5, -hh);
      ctx.lineTo(hw, -hh + 2);
      ctx.lineTo(hw, hh - chip);
      ctx.lineTo(hw - chip, hh);
      ctx.lineTo(-hw, hh);
      ctx.lineTo(-hw, -hh + chip);
      ctx.closePath();
      ctx.fill();

      // Wood grain streaks
      ctx.strokeStyle = 'rgba(34, 18, 8, 0.28)';
      ctx.lineWidth = 1;
      for (var g = 0; g < 3; g++) {
        var gy = -hh + 4 + g * (p.h * 0.3);
        ctx.beginPath();
        ctx.moveTo(-hw + 4, gy);
        ctx.quadraticCurveTo(0, gy + ((p.seed + g) % 3 - 1) * 2.2, hw - 4, gy + ((p.seed % 2) ? 1 : -1));
        ctx.stroke();
      }

      // Glue seepage / version-drift crack along top seam
      if (p.i % 2 === 1 || active) {
        ctx.strokeStyle = active ? 'rgba(251, 146, 60, 0.85)' : 'rgba(235, 195, 118, 0.42)';
        ctx.lineWidth = active ? 1.5 : 1;
        ctx.beginPath();
        var cx = -hw * 0.35 + ((p.seed % 10) * 0.07) * p.w;
        ctx.moveTo(cx, -hh);
        ctx.lineTo(cx + 5, -hh + p.h * 0.42);
        ctx.lineTo(cx + 2, -hh + p.h * 0.72);
        ctx.stroke();
      }

      // Plank border (highlights amber on hover/selection)
      ctx.strokeStyle = active ? '#fb923c' : 'rgba(255, 226, 190, 0.16)';
      ctx.lineWidth = active ? 1.8 : 1;
      ctx.stroke();

      // Label text stamped into the wood
      ctx.font = '700 11.5px ui-monospace, SFMono-Regular, Menlo, monospace';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillStyle = active ? '#fff7ed' : 'rgba(28, 15, 7, 0.92)';
      if (!active) {
        ctx.fillStyle = 'rgba(255, 241, 224, 0.88)';
      }
      ctx.fillText(p.spec.name, 0, 0.5);

      ctx.restore();
    }

    function draw() {
      ctx.save();
      ctx.scale(dpr, dpr);
      ctx.clearRect(0, 0, W, H);

      // Subtle warm dusty spotlight behind stack
      var bg = ctx.createRadialGradient(W * 0.5, H * 0.62, 18, W * 0.5, H * 0.62, W * 0.58);
      bg.addColorStop(0, 'rgba(180, 114, 58, 0.14)');
      bg.addColorStop(0.65, 'rgba(120, 74, 38, 0.04)');
      bg.addColorStop(1, 'rgba(20, 9, 22, 0)');
      ctx.fillStyle = bg;
      ctx.fillRect(0, 0, W, H);

      // Drifting dust motes
      for (var m = 0; m < motes.length; m++) {
        var mt = motes[m];
        ctx.fillStyle = 'rgba(244, 218, 185, ' + mt.a.toFixed(2) + ')';
        ctx.beginPath();
        ctx.arc(mt.x * W, mt.y * H, mt.r, 0, Math.PI * 2);
        ctx.fill();
      }

      // Studio ledge / narrow plinth the tower teeters on
      var ledgeY = H - 24;
      ctx.fillStyle = 'rgba(255, 226, 190, 0.08)';
      ctx.fillRect(W * 0.14, ledgeY, W * 0.72, 2);
      var pedW = Math.min(W * 0.44, 180);
      ctx.fillStyle = '#312119';
      ctx.fillRect(W * 0.5 - pedW * 0.5, ledgeY - 14, pedW, 14);
      ctx.strokeStyle = 'rgba(255, 220, 180, 0.16)';
      ctx.strokeRect(W * 0.5 - pedW * 0.5, ledgeY - 14, pedW, 14);

      // Draw planks from bottom to top
      for (var i = 0; i < planks.length; i++) {
        drawPlank(planks[i]);
      }

      ctx.restore();
    }

    function hitPlank(clientX, clientY) {
      var rect = canvas.getBoundingClientRect();
      var x = clientX - rect.left;
      var y = clientY - rect.top;
      for (var i = planks.length - 1; i >= 0; i--) {
        var p = planks[i];
        var dx = x - p.x;
        var dy = y - p.y;
        var cos = Math.cos(-p.angle);
        var sin = Math.sin(-p.angle);
        var lx = dx * cos - dy * sin;
        var ly = dx * sin + dy * cos;
        if (Math.abs(lx) <= p.w * 0.5 + 4 && Math.abs(ly) <= p.h * 0.5 + 2) {
          return i;
        }
      }
      return -1;
    }

    canvas.addEventListener('pointermove', function (e) {
      var hit = hitPlank(e.clientX, e.clientY);
      if (hit !== hoverIdx) {
        hoverIdx = hit;
        canvas.style.cursor = hit >= 0 ? 'pointer' : 'default';
        if (hit >= 0) {
          selectedIdx = hit;
          updateReadout(hit);
        }
        if (isReduced()) draw();
      }
    });

    canvas.addEventListener('pointerleave', function () {
      hoverIdx = -1;
      canvas.style.cursor = 'default';
      if (isReduced()) draw();
    });

    canvas.addEventListener('click', function (e) {
      var hit = hitPlank(e.clientX, e.clientY);
      if (hit >= 0) {
        triggerTopple(hit);
      } else {
        triggerTopple(3);
      }
    });

    if (nudgeBtn) {
      nudgeBtn.addEventListener('click', function () {
        var idx = hoverIdx >= 0 ? hoverIdx : Math.floor(2 + Math.random() * 5);
        triggerTopple(idx);
      });
    }
    if (resetBtn) {
      resetBtn.addEventListener('click', function () {
        buildPlanks();
        draw();
      });
    }

    function loop(ts) {
      if (!inView) {
        raf = 0;
        return;
      }
      if (!lastTs) lastTs = ts;
      var dt = Math.min(0.05, (ts - lastTs) / 1000);
      lastTs = ts;
      stepPhysics(dt);
      draw();
      if (!isReduced()) {
        raf = requestAnimationFrame(loop);
      } else {
        raf = 0;
      }
    }

    function ensureLoop() {
      if (isReduced()) {
        draw();
        return;
      }
      if (inView && !raf) {
        lastTs = 0;
        raf = requestAnimationFrame(loop);
      } else if (!inView && raf) {
        cancelAnimationFrame(raf);
        raf = 0;
      }
    }

    buildPlanks();
    updateReadout(selectedIdx);
    resize();

    if ('ResizeObserver' in window) {
      var ro = new ResizeObserver(resize);
      ro.observe(canvas);
    } else {
      window.addEventListener('resize', resize);
    }

    if ('IntersectionObserver' in window) {
      var io = new IntersectionObserver(function (entries) {
        inView = entries[0] && entries[0].isIntersecting;
        ensureLoop();
      }, { threshold: 0.05 });
      io.observe(canvas);
    }
    ensureLoop();
  }

  // ---------------------------------------------------------------------------
  // 3. The Fractally Better Diamond (WebGL2 Refractive Ray-Polyhedron + 12 Facets)
  // ---------------------------------------------------------------------------
  var CLUSTERS = [
    { id: 'language', label: 'Language and notation', hex: '#70b8ff', side: 'left', slotY: 0.24, firstIdx: 0 },
    { id: 'studio-sync', label: 'Studio and sync', hex: '#f385d1', side: 'left', slotY: 0.76, firstIdx: 5 },
    { id: 'proof-class', label: 'Checks and classroom', hex: '#45d9b8', side: 'right', slotY: 0.24, firstIdx: 8 },
    { id: 'data-speed', label: 'Data and speed', hex: '#fcbe57', side: 'right', slotY: 0.76, firstIdx: 11 },
  ];

  var FACETS = [
    {
      id: 'facet-scripting',
      cluster: 'language',
      replaces: 'Better than your scripting language',
      title: 'GPU shaders, Rust, TypeScript, interpreter and JIT',
      desc: 'Compiles to GPU shaders, Rust and TypeScript. While you edit, the interpreter and JIT rerun at once.',
      color: [0.44, 0.72, 1.0],
      hex: '#70b8ff',
      pos: [-0.30, 0.24, 0.16],
      yaw: 0.42,
      pitch: 0.20,
    },
    {
      id: 'facet-units-editor',
      cluster: 'language',
      replaces: 'Better than your programming language',
      title: 'Units, a live editor, references by hash',
      desc: 'Checked units and exact base-10 money. Drag numbers in the code, read values in the margin, and pin imports by hash.',
      color: [0.36, 0.78, 1.0],
      hex: '#5cc8ff',
      pos: [-0.42, 0.08, 0.22],
      yaw: 0.56,
      pitch: 0.10,
    },
    {
      id: 'facet-unicode-color',
      cluster: 'language',
      replaces: 'Better than your programming language',
      title: 'Unicode notation and oklch color',
      desc: 'Write Δθ, Σ and ≤ in the code, and colors as oklch values.',
      color: [0.58, 0.77, 0.99],
      hex: '#93c5fd',
      pos: [-0.18, 0.30, -0.18],
      yaw: 0.78,
      pitch: 0.24,
    },
    {
      id: 'facet-tables',
      cluster: 'language',
      replaces: 'Better than your programming language',
      title: 'Tables in the language',
      desc: 'Typed tables with unit columns are part of the language, after the clay ledgers of Uruk.',
      color: [0.51, 0.55, 0.97],
      hex: '#818cf8',
      pos: [-0.34, 0.14, -0.10],
      yaw: 0.28,
      pitch: 0.16,
    },
    {
      id: 'facet-data',
      cluster: 'data-speed',
      replaces: 'Better than your database or data lake',
      title: 'PRQL pipelines and Ascent Datalog',
      desc: 'Queries as PRQL pipelines, and recursive rules in Ascent Datalog.',
      color: [0.98, 0.75, 0.14],
      hex: '#fbbf24',
      pos: [0.34, -0.22, 0.20],
      yaw: -0.50,
      pitch: -0.06,
    },
    {
      id: 'facet-drawing',
      cluster: 'studio-sync',
      replaces: 'Better than your drawing app',
      title: 'Drawing, music, visuals and games together',
      desc: 'Play music in the picture you draw while friends draw beside you, code visuals, and turn them into a game.',
      color: [0.95, 0.52, 0.82],
      hex: '#f385d1',
      pos: [-0.34, -0.20, 0.20],
      yaw: 0.48,
      pitch: -0.05,
    },
    {
      id: 'facet-office',
      cluster: 'studio-sync',
      replaces: 'Better than your personal office suite',
      title: 'Encrypted and synced peer to peer',
      desc: 'Sheets, tables and drawings are encrypted on the device and sync peer to peer between your own devices.',
      color: [0.91, 0.47, 0.98],
      hex: '#e879f9',
      pos: [-0.22, -0.44, 0.14],
      yaw: 0.34,
      pitch: -0.14,
    },
    {
      id: 'facet-netcode',
      cluster: 'studio-sync',
      replaces: 'Better than your networked-app stack',
      title: 'CRDTs, rollback netcode and simulation',
      desc: 'CRDTs for documents, rollback netcode for games, and a deterministic simulator that fuzzes both.',
      color: [0.77, 0.71, 0.99],
      hex: '#c4b5fd',
      pos: [-0.14, -0.58, -0.10],
      yaw: 0.64,
      pitch: -0.18,
    },
    {
      id: 'facet-verification',
      cluster: 'proof-class',
      replaces: 'Better than your application platform',
      title: 'MC/DC, fuzzing, differential and mutation testing',
      desc: 'MC/DC coverage, fuzzing, differential and mutation testing, and check and ensures contracts.',
      color: [0.27, 0.85, 0.72],
      hex: '#45d9b8',
      pos: [0.30, 0.24, 0.16],
      yaw: -0.42,
      pitch: 0.20,
    },
    {
      id: 'facet-teaching',
      cluster: 'proof-class',
      replaces: 'Better than your teaching platform',
      title: 'Keystroke-level Tape Replay',
      desc: 'Replay every keystroke from first draft to final check, and see whether the work was written or pasted.',
      color: [0.18, 0.83, 0.75],
      hex: '#2dd4bf',
      pos: [0.40, 0.08, 0.18],
      yaw: -0.58,
      pitch: 0.12,
    },
    {
      id: 'facet-cs-toolchain',
      cluster: 'proof-class',
      replaces: 'Better than your CS class toolchain',
      title: 'Nothing to install',
      desc: 'Open a link and compile code, shaders, proofs and tables, with no toolchain, Makefile or Docker image to set up.',
      color: [0.20, 0.83, 0.60],
      hex: '#34d399',
      pos: [0.22, 0.30, -0.16],
      yaw: -0.76,
      pitch: 0.24,
    },
    {
      id: 'facet-speed',
      cluster: 'data-speed',
      replaces: 'Better than your tool on raw speed',
      title: 'From the GPU straight to the problem',
      desc: '3.5M chess games scanned in 1.20 ms in Chrome WebGPU (0.263 ms on native Metal AIR). That is 7.68x faster than in-memory DuckDB and 1,641x faster than 14-core mawk on the same M3 Max.',
      color: [0.99, 0.74, 0.34],
      hex: '#fcbe57',
      pos: [0.20, -0.52, 0.14],
      yaw: -0.26,
      pitch: -0.14,
    },
  ];

  // Camera framing shared by WebGL2 shader and 3D-to-2D leader projection
  var CAM_Y = -0.25;
  var CAM_Z = 4.15;
  var CAM_FOCAL = 1.68;

  // Exact WebGL2 Brilliant-Cut Diamond Fragment Shader (zero WebGPU / zero compute)
  var VERT_SRC = [
    '#version 300 es',
    'precision highp float;',
    'const vec2 POS[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));',
    'out vec2 vUv;',
    'void main() {',
    '  vec2 p = POS[gl_VertexID];',
    '  vUv = p * 0.5 + 0.5;',
    '  gl_Position = vec4(p, 0.0, 1.0);',
    '}',
  ].join('\n');

  var FRAG_SRC = [
    '#version 300 es',
    'precision highp float;',
    'in vec2 vUv;',
    'out vec4 fragColor;',
    'uniform vec2 uRes;',
    'uniform float uTime;',
    'uniform float uYaw;',
    'uniform float uPitch;',
    'uniform vec3 uCorePos;',
    'uniform vec3 uCoreColor;',
    '',
    'mat3 rotY(float a) {',
    '  float c = cos(a), s = sin(a);',
    '  return mat3(c, 0.0, -s, 0.0, 1.0, 0.0, s, 0.0, c);',
    '}',
    'mat3 rotX(float a) {',
    '  float c = cos(a), s = sin(a);',
    '  return mat3(1.0, 0.0, 0.0, 0.0, c, s, 0.0, -s, c);',
    '}',
    '',
    '// Exact 26-plane brilliant-cut diamond convex polyhedron:',
    '// 52% table, 35 deg crown bezels, upper girdle facets, 42 deg pavilion, culet.',
    'void clipPlane(vec3 ro, vec3 rd, vec3 n, float d, inout float t0, inout float t1, inout vec3 n0, inout vec3 n1, inout float edgeMin) {',
    '  float num = d - dot(ro, n);',
    '  float den = dot(rd, n);',
    '  if (abs(den) < 1e-6) {',
    '    if (num < 0.0) { t0 = 1e9; t1 = -1e9; }',
    '    return;',
    '  }',
    '  float t = num / den;',
    '  if (den < 0.0) {',
    '    if (t > t0) {',
    '      edgeMin = min(edgeMin, t - t0);',
    '      t0 = t; n0 = n;',
    '    } else {',
    '      edgeMin = min(edgeMin, t0 - t);',
    '    }',
    '  } else {',
    '    if (t < t1) { t1 = t; n1 = n; }',
    '  }',
    '}',
    '',
    'bool intersectDiamond(vec3 ro, vec3 rd, out float t0, out float t1, out vec3 n0, out vec3 n1, out float edge) {',
    '  t0 = -1e6; t1 = 1e6;',
    '  n0 = vec3(0.0, 1.0, 0.0); n1 = vec3(0.0, -1.0, 0.0);',
    '  edge = 1e6;',
    '  // Table (top) and tiny culet (bottom)',
    '  clipPlane(ro, rd, vec3(0.0, 1.0, 0.0), 0.37, t0, t1, n0, n1, edge);',
    '  clipPlane(ro, rd, vec3(0.0, -1.0, 0.0), 0.88, t0, t1, n0, n1, edge);',
    '  const float PI = 3.14159265;',
    '  // 8-fold brilliant symmetry: crown bezels (35 deg), upper girdle (47 deg), pavilion mains (42 deg)',
    '  for (int i = 0; i < 8; i++) {',
    '    float a = float(i) * (PI * 0.25);',
    '    float b = a + (PI * 0.125);',
    '    vec3 nCrown = normalize(vec3(cos(a) * 0.5736, 0.8192, sin(a) * 0.5736));',
    '    clipPlane(ro, rd, nCrown, 0.60, t0, t1, n0, n1, edge);',
    '    vec3 nGirdle = normalize(vec3(cos(b) * 0.7314, 0.6820, sin(b) * 0.7314));',
    '    clipPlane(ro, rd, nGirdle, 0.68, t0, t1, n0, n1, edge);',
    '    vec3 nPav = normalize(vec3(cos(a) * 0.7431, -0.6691, sin(a) * 0.7431));',
    '    clipPlane(ro, rd, nPav, 0.64, t0, t1, n0, n1, edge);',
    '    vec3 nLower = normalize(vec3(cos(b) * 0.7660, -0.6428, sin(b) * 0.7660));',
    '    clipPlane(ro, rd, nLower, 0.66, t0, t1, n0, n1, edge);',
    '  }',
    '  return t0 < t1 && t1 > 0.0;',
    '}',
    '',
    'vec3 envStudio(vec3 d) {',
    '  vec3 base = mix(vec3(0.055, 0.024, 0.068), vec3(0.16, 0.075, 0.19), clamp(d.y * 0.5 + 0.5, 0.0, 1.0));',
    '  float k1 = smoothstep(0.68, 0.96, dot(d, normalize(vec3(0.55, 0.72, 0.42))));',
    '  float k2 = smoothstep(0.62, 0.94, dot(d, normalize(vec3(-0.78, 0.35, 0.52))));',
    '  float k3 = smoothstep(0.58, 0.93, dot(d, normalize(vec3(0.68, -0.42, 0.58))));',
    '  float ring = smoothstep(0.84, 0.985, d.y) * 1.4;',
    '  float strip = pow(max(0.0, 1.0 - abs(d.x * 1.4 - d.y * 0.6)), 14.0) * 0.55;',
    '  vec3 col = base;',
    '  col += vec3(1.05, 0.98, 0.94) * k1 * 2.1;',
    '  col += vec3(0.56, 0.82, 1.15) * k2 * 1.75;',
    '  col += vec3(1.02, 0.44, 0.86) * k3 * 1.35;',
    '  col += vec3(0.95, 0.98, 1.05) * (ring + strip);',
    '  return col;',
    '}',
    '',
    'float traceChannel(vec3 hitPos, vec3 rdIn, vec3 nEnter, float ior, mat3 invRot, out vec3 exitTint) {',
    '  vec3 dir = refract(rdIn, nEnter, 1.0 / ior);',
    '  vec3 pos = hitPos + dir * 0.002;',
    '  float accum = 0.0;',
    '  exitTint = vec3(0.0);',
    '  float energy = 1.0;',
    '  for (int b = 0; b < 4; b++) {',
    '    float t0, t1, ed;',
    '    vec3 n0, n1;',
    '    if (!intersectDiamond(pos, dir, t0, t1, n0, n1, ed)) break;',
    '    vec3 pOut = pos + dir * t1;',
    '    vec3 seg = pOut - pos;',
    '    float segLen = max(length(seg), 1e-4);',
    '    float proj = clamp(dot(uCorePos - pos, seg) / (segLen * segLen), 0.0, 1.0);',
    '    float dCore = length((pos + seg * proj) - uCorePos);',
    '    float coreGlow = exp(-dCore * dCore * 14.0) * 0.62 * energy;',
    '    exitTint += uCoreColor * coreGlow;',
    '',
    '    vec3 outDir = refract(dir, -n1, ior);',
    '    if (length(outDir) < 0.001) {',
    '      dir = reflect(dir, -n1);',
    '      pos = pOut + dir * 0.002;',
    '      energy *= 0.90;',
    '    } else {',
    '      vec3 worldOut = normalize(invRot * outDir);',
    '      vec3 sampleEnv = envStudio(worldOut);',
    '      float fres = pow(1.0 - max(0.0, dot(-dir, n1)), 3.0);',
    '      accum += dot(sampleEnv, vec3(0.333)) * (1.0 - fres) * energy;',
    '      exitTint += sampleEnv * (1.0 - fres) * energy;',
    '      dir = reflect(dir, -n1);',
    '      pos = pOut + dir * 0.002;',
    '      energy *= 0.35 + fres * 0.55;',
    '    }',
    '  }',
    '  return accum;',
    '}',
    '',
    'void main() {',
    '  vec2 uv = (gl_FragCoord.xy - 0.5 * uRes) / min(uRes.x, uRes.y);',
    '  vec3 bg = vec3(0.078, 0.035, 0.086);',
    '  float halo = exp(-dot(uv, uv) * 4.4);',
    '  bg += mix(vec3(0.26, 0.10, 0.26), uCoreColor * 0.28, 0.48) * halo * 0.52;',
    '  vec2 cUv = (uv - vec2(0.0, -0.34)) * vec2(1.6, 5.8);',
    '  float caustic = exp(-dot(cUv, cUv) * 2.6);',
    '  float shimmer = 0.74 + 0.26 * sin(uTime * 1.4 + uv.x * 16.0);',
    '  bg += (vec3(0.55, 0.80, 1.0) * 0.15 + uCoreColor * 0.22) * caustic * shimmer;',
    '',
    '  vec3 roWorld = vec3(0.0, -0.25, 4.15);',
    '  vec3 rdWorld = normalize(vec3(uv, -1.68));',
    '  mat3 rot = rotX(uPitch) * rotY(uYaw);',
    '  mat3 invRot = transpose(rot);',
    '  vec3 ro = rot * roWorld;',
    '  vec3 rd = rot * rdWorld;',
    '',
    '  float t0, t1, edge;',
    '  vec3 n0, n1;',
    '  if (!intersectDiamond(ro, rd, t0, t1, n0, n1, edge)) {',
    '    fragColor = vec4(bg, 1.0);',
    '    return;',
    '  }',
    '',
    '  vec3 hit = ro + rd * t0;',
    '  vec3 nWorld = normalize(invRot * n0);',
    '  vec3 rWorld = reflect(rdWorld, nWorld);',
    '  float ndv = max(0.0, dot(-rd, n0));',
    '  float fresnel = 0.17 + 0.83 * pow(1.0 - ndv, 4.2);',
    '',
    '  // Real chromatic dispersion across R (2.407), G (2.417), B (2.451)',
    '  vec3 tintR, tintG, tintB;',
    '  traceChannel(hit, rd, n0, 2.407, invRot, tintR);',
    '  traceChannel(hit, rd, n0, 2.417, invRot, tintG);',
    '  traceChannel(hit, rd, n0, 2.451, invRot, tintB);',
    '  vec3 refracted = vec3(tintR.r * 1.12, tintG.g * 1.08, tintB.b * 1.18);',
    '',
    '  vec3 reflected = envStudio(rWorld);',
    '  float bevel = (1.0 - smoothstep(0.0, 0.036, edge)) * 0.62;',
    '  vec3 col = mix(refracted, reflected, fresnel);',
    '  col += vec3(0.95, 0.97, 1.0) * bevel;',
    '  col += vec3(0.45, 0.78, 1.0) * bevel * 0.35 + uCoreColor * bevel * 0.25;',
    '',
    '  col = (col * (2.51 * col + 0.03)) / (col * (2.43 * col + 0.59) + 0.14);',
    '  col = pow(clamp(col, 0.0, 1.0), vec3(0.92));',
    '  fragColor = vec4(col, 1.0);',
    '}',
  ].join('\n');

  function compileShader(gl, type, src) {
    var sh = gl.createShader(type);
    if (!sh) return null;
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
      gl.deleteShader(sh);
      return null;
    }
    return sh;
  }

  function createDiamondProgram(gl) {
    var vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC);
    var fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
    if (!vs || !fs) return null;
    var prog = gl.createProgram();
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      gl.deleteProgram(prog);
      return null;
    }
    return prog;
  }

  // Exact inverse of shader's rot = rotX(pitch) * rotY(yaw)
  function projectLatticePoint(pos, W, H, curYaw, curPitch) {
    var x = pos[0], y = pos[1], z = pos[2];
    var cp = Math.cos(curPitch), sp = Math.sin(curPitch);
    var y1 = y * cp + z * sp;
    var z1 = -y * sp + z * cp;
    var cy = Math.cos(curYaw), sy = Math.sin(curYaw);
    var x2 = x * cy - z1 * sy;
    var z2 = x * sy + z1 * cy;
    var dz = CAM_Z - z2;
    var ux = (x2 * CAM_FOCAL) / dz;
    var uy = ((y1 - CAM_Y) * CAM_FOCAL) / dz;
    var minDim = Math.min(W, H);
    return {
      px: W * 0.5 + ux * minDim,
      py: H * 0.5 - uy * minDim,
      depth: z2,
    };
  }

  // 2D Canvas crystalline fallback (used only if WebGL2 is unavailable)
  function drawDiamond2D(ctx, W, H, yaw, pitch, activePrim) {
    ctx.clearRect(0, 0, W, H);
    var cx = W * 0.5;
    var cy = H * 0.5;
    var minDim = Math.min(W, H);

    var bg = ctx.createRadialGradient(cx, cy, 10, cx, cy, minDim * 0.48);
    bg.addColorStop(0, 'rgba(243, 133, 209, 0.20)');
    bg.addColorStop(0.55, 'rgba(82, 212, 250, 0.08)');
    bg.addColorStop(1, 'rgba(20, 9, 22, 0)');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, W, H);

    function rot(p) {
      var pr = projectLatticePoint(p, W, H, yaw, pitch);
      return [pr.px, pr.py, pr.depth];
    }

    var table = [];
    var girdle = [];
    var N = 8;
    for (var i = 0; i < N; i++) {
      var a = (i / N) * Math.PI * 2;
      table.push(rot([Math.cos(a) * 0.52, 0.37, Math.sin(a) * 0.52]));
      girdle.push(rot([Math.cos(a + Math.PI / N) * 0.90, 0.04, Math.sin(a + Math.PI / N) * 0.90]));
    }
    var culet = rot([0, -0.88, 0]);

    var faces = [];
    faces.push({ pts: table, z: table.reduce(function (s, p) { return s + p[2]; }, 0) / N, kind: 'table', idx: 0 });
    for (var k = 0; k < N; k++) {
      var kn = (k + 1) % N;
      var kp = (k - 1 + N) % N;
      faces.push({
        pts: [table[k], table[kn], girdle[k]],
        z: (table[k][2] + table[kn][2] + girdle[k][2]) / 3,
        kind: 'crown',
        idx: k,
      });
      faces.push({
        pts: [table[k], girdle[kp], girdle[k]],
        z: (table[k][2] + girdle[kp][2] + girdle[k][2]) / 3,
        kind: 'bezel',
        idx: k,
      });
      faces.push({
        pts: [girdle[kp], girdle[k], culet],
        z: (girdle[kp][2] + girdle[k][2] + culet[2]) / 3,
        kind: 'pavilion',
        idx: k,
      });
    }
    faces.sort(function (a, b) { return a.z - b.z; });

    faces.forEach(function (f) {
      ctx.beginPath();
      ctx.moveTo(f.pts[0][0], f.pts[0][1]);
      for (var m = 1; m < f.pts.length; m++) ctx.lineTo(f.pts[m][0], f.pts[m][1]);
      ctx.closePath();

      var lit = Math.max(0.18, Math.min(1, 0.52 + f.z * 0.48 + (f.idx % 2 === 0 ? 0.12 : -0.06)));
      if (f.kind === 'table') {
        ctx.fillStyle = 'rgba(235, 245, 255, 0.42)';
      } else if (f.kind === 'crown') {
        ctx.fillStyle = 'rgba(' + Math.round(140 + lit * 110) + ',' + Math.round(180 + lit * 70) + ',255,' + (0.28 + lit * 0.34).toFixed(2) + ')';
      } else if (f.kind === 'bezel') {
        ctx.fillStyle = activePrim.hex + '44';
      } else {
        ctx.fillStyle = 'rgba(' + Math.round(90 + lit * 140) + ',' + Math.round(115 + lit * 120) + ',210,' + (0.22 + lit * 0.35).toFixed(2) + ')';
      }
      ctx.fill();
      ctx.strokeStyle = 'rgba(255, 255, 255, ' + (0.28 + lit * 0.45).toFixed(2) + ')';
      ctx.lineWidth = 1.1;
      ctx.stroke();
    });
  }

  function initDiamond(root) {
    var canvas = root.querySelector('[data-diamond-canvas]');
    var leadersSvg = root.querySelector('[data-diamond-leaders]');
    var nodesLayer = root.querySelector('[data-diamond-nodes]');
    if (!canvas) return;

    var titleEl = root.querySelector('[data-gem-title]');
    var subEl = root.querySelector('[data-gem-sub]');
    var descEl = root.querySelector('[data-gem-desc]');
    var linkEl = root.querySelector('[data-gem-link]');
    var railBtns = Array.prototype.slice.call(root.querySelectorAll('[data-gem-facet]'));

    var routeStyle = root.getAttribute('data-route-style') || 'file';
    var foundationsBase = routeStyle === 'dir' ? '/foundations/' : '/foundations';

    var gl = null;
    var prog = null;
    var ctx2d = null;
    var locs = {};

    try {
      gl = canvas.getContext('webgl2', { antialias: true, alpha: false, powerPreference: 'default' });
      if (gl) {
        prog = createDiamondProgram(gl);
        if (!prog) {
          gl = null;
        } else {
          locs.res = gl.getUniformLocation(prog, 'uRes');
          locs.time = gl.getUniformLocation(prog, 'uTime');
          locs.yaw = gl.getUniformLocation(prog, 'uYaw');
          locs.pitch = gl.getUniformLocation(prog, 'uPitch');
          locs.corePos = gl.getUniformLocation(prog, 'uCorePos');
          locs.coreColor = gl.getUniformLocation(prog, 'uCoreColor');
        }
      }
    } catch (_e) {
      gl = null;
    }

    if (!gl) {
      ctx2d = canvas.getContext('2d');
    }

    var activeIdx = 0;
    var yaw = 0.22;
    var pitch = 0.14;
    var targetYaw = 0.22;
    var targetPitch = 0.14;
    var pointerOffsetX = 0;
    var pointerOffsetY = 0;
    var userFocused = false;
    var userFocusUntil = 0;
    var time = 0;
    var inView = true;
    var raf = 0;
    var lastTs = 0;
    var W = 480;
    var H = 416;
    var dpr = Math.min(window.devicePixelRatio || 1, 2);

    var curCorePos = FACETS[0].pos.slice();
    var curCoreCol = FACETS[0].color.slice();

    // Build 4 strictly non-overlapping corner cluster callouts (2 left, 2 right)
    var clusterEls = [];
    if (nodesLayer) {
      nodesLayer.innerHTML = '';
      CLUSTERS.forEach(function (cl, cIdx) {
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'gem-callout';
        btn.setAttribute('data-cluster-id', cl.id);
        btn.setAttribute('data-side', cl.side);
        btn.setAttribute('aria-label', cl.label);
        btn.style.setProperty('--node-color', cl.hex);
        btn.style.top = (cl.slotY * 100).toFixed(1) + '%';
        btn.innerHTML =
          '<span class="gem-callout-dot" aria-hidden="true"></span>' +
          '<span class="gem-callout-label">' + cl.label + '</span>';
        btn.addEventListener('click', function () {
          // Cycle to next facet inside this cluster if already active, else jump to its lead facet
          var current = FACETS[activeIdx];
          if (current && current.cluster === cl.id) {
            var members = [];
            for (var k = 0; k < FACETS.length; k++) {
              if (FACETS[k].cluster === cl.id) members.push(k);
            }
            var posInCluster = members.indexOf(activeIdx);
            var nextIdx = members[(posInCluster + 1) % members.length];
            selectFacet(nextIdx, true);
          } else {
            selectFacet(cl.firstIdx, true);
          }
        });
        btn.addEventListener('mouseenter', function () {
          var current = FACETS[activeIdx];
          if (!current || current.cluster !== cl.id) {
            selectFacet(cl.firstIdx, false);
          }
        });
        nodesLayer.appendChild(btn);
        clusterEls.push(btn);
      });
    }

    // Build SVG leader elements (4 cluster elbow leaders + 12 interior facet vertices + active pulse ring)
    var SVG_NS = 'http://www.w3.org/2000/svg';
    var leaderLines = [];
    var facetDots = [];
    var activeRing = null;
    if (leadersSvg) {
      leadersSvg.innerHTML = '';

      CLUSTERS.forEach(function (cl) {
        var line = document.createElementNS(SVG_NS, 'path');
        line.setAttribute('fill', 'none');
        line.setAttribute('stroke', cl.hex);
        line.setAttribute('stroke-linecap', 'round');
        line.setAttribute('stroke-linejoin', 'round');
        leadersSvg.appendChild(line);
        leaderLines.push(line);
      });

      FACETS.forEach(function (facet) {
        var dot = document.createElementNS(SVG_NS, 'circle');
        dot.setAttribute('fill', facet.hex);
        dot.setAttribute('stroke', '#140916');
        dot.setAttribute('stroke-width', '1.1');
        leadersSvg.appendChild(dot);
        facetDots.push(dot);
      });

      activeRing = document.createElementNS(SVG_NS, 'circle');
      activeRing.setAttribute('fill', 'none');
      activeRing.setAttribute('stroke-width', '1.6');
      leadersSvg.appendChild(activeRing);
    }

    function selectFacet(idx, lockRotation) {
      activeIdx = idx;
      var facet = FACETS[idx];
      if (!facet) return;
      if (titleEl) titleEl.textContent = facet.replaces;
      if (subEl) subEl.textContent = facet.title;
      if (descEl) descEl.textContent = facet.desc;
      if (linkEl) linkEl.setAttribute('href', foundationsBase + '#' + facet.id);
      railBtns.forEach(function (b, i) {
        var on = i === idx;
        b.setAttribute('aria-selected', on ? 'true' : 'false');
        b.tabIndex = on ? 0 : -1;
      });
      clusterEls.forEach(function (el, i) {
        el.dataset.active = CLUSTERS[i].id === facet.cluster ? 'true' : 'false';
      });
      if (lockRotation) {
        userFocused = true;
        userFocusUntil = performance.now() + 4500;
        targetYaw = facet.yaw;
        targetPitch = facet.pitch;
      }
      if (isReduced()) {
        yaw = facet.yaw;
        pitch = facet.pitch;
        curCorePos = facet.pos.slice();
        curCoreCol = facet.color.slice();
        renderFrame();
      }
    }

    railBtns.forEach(function (btn, idx) {
      btn.addEventListener('click', function () {
        selectFacet(idx, true);
      });
      btn.addEventListener('keydown', function (e) {
        if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
          e.preventDefault();
          var next = e.key === 'ArrowRight' ? (idx + 1) % railBtns.length : (idx - 1 + railBtns.length) % railBtns.length;
          railBtns[next].focus();
          selectFacet(next, true);
        }
      });
    });

    var stage = canvas.parentElement;
    if (stage) {
      stage.addEventListener('pointermove', function (e) {
        var rect = stage.getBoundingClientRect();
        var nx = ((e.clientX - rect.left) / rect.width) * 2 - 1;
        var ny = ((e.clientY - rect.top) / rect.height) * 2 - 1;
        pointerOffsetX = nx * 0.36;
        pointerOffsetY = ny * 0.22;
      });
      stage.addEventListener('pointerleave', function () {
        pointerOffsetX = 0;
        pointerOffsetY = 0;
      });
    }

    function updateLeaders(curYaw, curPitch) {
      if (!leadersSvg || !leaderLines.length) return;
      leadersSvg.setAttribute('viewBox', '0 0 ' + W + ' ' + H);

      var pts = [];
      for (var i = 0; i < FACETS.length; i++) {
        pts.push(projectLatticePoint(FACETS[i].pos, W, H, curYaw, curPitch));
      }

      // Draw all 12 interior facet vertices
      var activeFacet = FACETS[activeIdx];
      for (var f = 0; f < FACETS.length; f++) {
        var p = pts[f];
        var isAct = f === activeIdx;
        var sameCluster = FACETS[f].cluster === activeFacet.cluster;
        var dot = facetDots[f];
        dot.setAttribute('cx', p.px.toFixed(1));
        dot.setAttribute('cy', p.py.toFixed(1));
        dot.setAttribute('r', isAct ? '5.0' : (sameCluster ? '3.3' : '2.2'));
        dot.setAttribute('opacity', isAct ? '1' : (sameCluster ? '0.85' : '0.42'));
      }

      if (activeRing && pts[activeIdx]) {
        activeRing.setAttribute('cx', pts[activeIdx].px.toFixed(1));
        activeRing.setAttribute('cy', pts[activeIdx].py.toFixed(1));
        activeRing.setAttribute('r', '10.2');
        activeRing.setAttribute('stroke', activeFacet.hex);
        activeRing.setAttribute('stroke-opacity', '0.82');
      }

      // Connect each of the 4 corner cluster callouts cleanly to its target interior vertex
      for (var j = 0; j < CLUSTERS.length; j++) {
        var cl = CLUSTERS[j];
        var isActiveCluster = cl.id === activeFacet.cluster;
        var targetFacetIdx = isActiveCluster ? activeIdx : cl.firstIdx;
        var tp = pts[targetFacetIdx];
        var btn = clusterEls[j];

        var dockY = cl.slotY * H;
        var dockX = cl.side === 'left' ? 154 : W - 154;
        if (btn && btn.offsetWidth > 0) {
          dockX = cl.side === 'left'
            ? btn.offsetLeft + btn.offsetWidth + 2
            : btn.offsetLeft - 2;
        }
        var elbowX = cl.side === 'left'
          ? Math.min(tp.px - 10, dockX + 20)
          : Math.max(tp.px + 10, dockX - 20);

        var line = leaderLines[j];
        line.setAttribute(
          'd',
          'M ' + tp.px.toFixed(1) + ' ' + tp.py.toFixed(1) +
          ' L ' + elbowX.toFixed(1) + ' ' + dockY.toFixed(1) +
          ' L ' + dockX.toFixed(1) + ' ' + dockY.toFixed(1)
        );
        line.setAttribute('stroke', isActiveCluster ? activeFacet.hex : cl.hex);
        line.setAttribute('stroke-width', isActiveCluster ? '2.0' : '1.05');
        line.setAttribute('stroke-opacity', isActiveCluster ? '0.95' : '0.35');
      }
    }

    function resize() {
      var rect = canvas.getBoundingClientRect();
      if (rect.width < 10 || rect.height < 10) return;
      W = rect.width;
      H = rect.height;
      dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(W * dpr);
      canvas.height = Math.round(H * dpr);
      renderFrame();
    }

    function renderFrame() {
      var curYaw = yaw + pointerOffsetX;
      var curPitch = Math.max(-0.42, Math.min(0.48, pitch + pointerOffsetY));

      if (gl && prog) {
        gl.viewport(0, 0, canvas.width, canvas.height);
        gl.useProgram(prog);
        gl.uniform2f(locs.res, canvas.width, canvas.height);
        gl.uniform1f(locs.time, time);
        gl.uniform1f(locs.yaw, curYaw);
        gl.uniform1f(locs.pitch, curPitch);
        gl.uniform3f(locs.corePos, curCorePos[0], curCorePos[1], curCorePos[2]);
        gl.uniform3f(locs.coreColor, curCoreCol[0], curCoreCol[1], curCoreCol[2]);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
      } else if (ctx2d) {
        ctx2d.save();
        ctx2d.scale(dpr, dpr);
        drawDiamond2D(ctx2d, W, H, curYaw, curPitch, FACETS[activeIdx]);
        ctx2d.restore();
      }

      updateLeaders(curYaw, curPitch);
    }

    function loop(ts) {
      if (!inView) {
        raf = 0;
        return;
      }
      if (!lastTs) lastTs = ts;
      var dt = Math.min(0.05, (ts - lastTs) / 1000);
      lastTs = ts;
      time += dt;

      var facet = FACETS[activeIdx];
      var lerpK = Math.min(1, dt * 4.5);
      for (var c = 0; c < 3; c++) {
        curCorePos[c] += (facet.pos[c] - curCorePos[c]) * lerpK;
        curCoreCol[c] += (facet.color[c] - curCoreCol[c]) * lerpK;
      }

      if (userFocused && performance.now() > userFocusUntil) {
        userFocused = false;
      }
      if (userFocused) {
        yaw += (targetYaw - yaw) * Math.min(1, dt * 4.0);
        pitch += (targetPitch - pitch) * Math.min(1, dt * 4.0);
      } else if (!isReduced()) {
        yaw += dt * 0.24;
        pitch += (0.14 + Math.sin(time * 0.45) * 0.05 - pitch) * Math.min(1, dt * 2.5);
      }

      renderFrame();

      if (!isReduced()) {
        raf = requestAnimationFrame(loop);
      } else {
        raf = 0;
      }
    }

    function ensureLoop() {
      if (isReduced()) {
        renderFrame();
        return;
      }
      if (inView && !raf) {
        lastTs = 0;
        raf = requestAnimationFrame(loop);
      } else if (!inView && raf) {
        cancelAnimationFrame(raf);
        raf = 0;
      }
    }

    selectFacet(0, false);
    resize();

    if ('ResizeObserver' in window) {
      var ro = new ResizeObserver(resize);
      ro.observe(canvas);
    } else {
      window.addEventListener('resize', resize);
    }

    if ('IntersectionObserver' in window) {
      var io = new IntersectionObserver(function (entries) {
        inView = entries[0] && entries[0].isIntersecting;
        ensureLoop();
      }, { threshold: 0.05 });
      io.observe(canvas);
    }
    ensureLoop();
  }

  function boot() {
    initCopyControls();
    document.querySelectorAll('[data-diamond-stack]').forEach(function (root) {
      initWoodStack(root);
      initDiamond(root);
    });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
})();
