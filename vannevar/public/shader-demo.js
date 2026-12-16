// WebGL2 runtime for the homepage shader card (no dependencies).
// Safety: pure WebGL2 fragment shader with static bounded loop guard
// (max 50 outer / 4 inner steps, hard pixel fuel cap of 400 loop checks).
(function () {
  'use strict';

  var PRESETS = {
    original: {
      label: "Xor's Fire",
      prefix: 'Adapted from',
      suffix: '. Preset variations adjust palette, twist, and tempo.',
      code: [
        '// Adapted from Xor\'s "Fire" (fragcoord.xyz/s/3zoe0vgo)',
        'vec2 centered = frag_xy * 2.0 - resolution;',
        'vec3 ray_dir = normalize(vec3(centered, -resolution.y));',
        'vec3 palette = vec3(7.0, 2.0, 3.0);',
        'vec3 glow = vec3(0.0);',
        'float depth = 0.0;',
        '',
        'for (int i = 0; i < 50; i++) {',
        '  vec3 pos = ray_dir * depth;',
        '  pos.z += 5.0 + cos(time);',
        '',
        '  // Helical twist and upward taper',
        '  float twist = time + pos.y * 0.5;',
        '  float taper = max(pos.y * 0.1 + 1.0, 0.1);',
        '  float c = cos(twist), s = sin(twist);',
        '  pos.xz = (pos.xz * mat2(c, -s, s, c)) / taper;',
        '',
        '  // 4-octave cosine turbulence fold',
        '  for (float freq = 2.0; freq < 15.0; freq /= 0.6) {',
        '    vec3 drift = pos.yzx - vec3(time * 10.0, 0.0, 0.0);',
        '    vec3 turbulence = cos(drift * freq + time) / freq;',
        '    pos += turbulence;',
        '  }',
        '',
        '  float radial = length(pos.xz) + pos.y * 0.3 - 0.5;',
        '  float step_dist = 0.01 + abs(radial) / 7.0;',
        '  depth += step_dist;',
        '  glow += (sin(depth / 3.0 + palette) + 1.1) / step_dist;',
        '}',
        '',
        'color = tanh(glow / 1000.0);',
      ].join('\n'),
    },
    nebula: {
      label: 'Slow Nebula',
      prefix: 'Vannevar palette/tempo variation derived from',
      suffix: '.',
      code: [
        '// Vannevar palette/tempo variation derived from Xor\'s "Fire"',
        'vec2 centered = frag_xy * 2.0 - resolution;',
        'vec3 ray_dir = normalize(vec3(centered, -resolution.y));',
        'vec3 palette = vec3(5.0, 1.4, 2.2);',
        'vec3 glow = vec3(0.0);',
        'float depth = 0.0;',
        'float slow_time = time * 0.35;',
        '',
        'for (int i = 0; i < 50; i++) {',
        '  vec3 pos = ray_dir * depth;',
        '  pos.z += 5.4 + cos(slow_time);',
        '',
        '  // Gentle low-twist drift',
        '  float twist = slow_time + pos.y * 0.28;',
        '  float taper = max(pos.y * 0.08 + 1.0, 0.15);',
        '  float c = cos(twist), s = sin(twist);',
        '  pos.xz = (pos.xz * mat2(c, -s, s, c)) / taper;',
        '',
        '  // 4-octave cosine turbulence fold',
        '  for (float freq = 2.0; freq < 15.0; freq /= 0.6) {',
        '    vec3 drift = pos.yzx - vec3(slow_time * 10.0, 0.0, 0.0);',
        '    vec3 turbulence = cos(drift * freq + time * 0.4) / freq;',
        '    pos += turbulence;',
        '  }',
        '',
        '  float radial = length(pos.xz) + pos.y * 0.22 - 0.6;',
        '  float step_dist = 0.012 + abs(radial) / 7.0;',
        '  depth += step_dist;',
        '  glow += (sin(depth / 3.5 + palette) + 1.15) / step_dist;',
        '}',
        '',
        'color = tanh(glow / 850.0);',
      ].join('\n'),
    },
    violet: {
      label: 'Electric Violet',
      prefix: 'Vannevar palette/tempo variation derived from',
      suffix: '.',
      code: [
        '// Vannevar palette/tempo variation derived from Xor\'s "Fire"',
        'vec2 centered = frag_xy * 2.0 - resolution;',
        'vec3 ray_dir = normalize(vec3(centered, -resolution.y));',
        'vec3 palette = vec3(1.1, 4.2, 0.4);',
        'vec3 glow = vec3(0.0);',
        'float depth = 0.0;',
        'float fast_time = time * 1.1;',
        '',
        'for (int i = 0; i < 50; i++) {',
        '  vec3 pos = ray_dir * depth;',
        '  pos.z += 4.8 + cos(time * 1.15);',
        '',
        '  // Tight Redbud-violet helical twist',
        '  float twist = fast_time + pos.y * 0.78;',
        '  float taper = max(pos.y * 0.12 + 1.0, 0.1);',
        '  float c = cos(twist), s = sin(twist);',
        '  pos.xz = (pos.xz * mat2(c, -s, s, c)) / taper;',
        '',
        '  // 4-octave cosine turbulence fold',
        '  for (float freq = 2.0; freq < 15.0; freq /= 0.6) {',
        '    vec3 drift = pos.yzx - vec3(fast_time * 10.0, 0.0, 0.0);',
        '    vec3 turbulence = cos(drift * freq + time) / freq;',
        '    pos += turbulence;',
        '  }',
        '',
        '  float radial = length(pos.xz) + pos.y * 0.32 - 0.48;',
        '  float step_dist = 0.01 + abs(radial) / 7.0;',
        '  depth += step_dist;',
        '  glow += (sin(depth / 2.6 + palette) + 1.15) / step_dist;',
        '}',
        '',
        'color = tanh(glow / 1050.0);',
      ].join('\n'),
    },
    flare: {
      label: 'Solar Flare',
      prefix: 'Vannevar palette/tempo variation derived from',
      suffix: '.',
      code: [
        '// Vannevar palette/tempo variation derived from Xor\'s "Fire"',
        'vec2 centered = frag_xy * 2.0 - resolution;',
        'vec3 ray_dir = normalize(vec3(centered, -resolution.y));',
        'vec3 palette = vec3(0.2, 1.3, 2.7);',
        'vec3 glow = vec3(0.0);',
        'float depth = 0.0;',
        'float flare_time = time * 0.9;',
        '',
        'for (int i = 0; i < 50; i++) {',
        '  vec3 pos = ray_dir * depth;',
        '  pos.z += 5.1 + cos(flare_time);',
        '',
        '  // Warm amber-crimson helical curl',
        '  float twist = flare_time + pos.y * 0.55;',
        '  float taper = max(pos.y * 0.1 + 1.0, 0.1);',
        '  float c = cos(twist), s = sin(twist);',
        '  pos.xz = (pos.xz * mat2(c, -s, s, c)) / taper;',
        '',
        '  // 4-octave cosine turbulence fold',
        '  for (float freq = 2.0; freq < 15.0; freq /= 0.62) {',
        '    vec3 drift = pos.yzx - vec3(time * 9.5, 0.0, 0.0);',
        '    vec3 turbulence = cos(drift * freq + time) / freq;',
        '    pos += turbulence;',
        '  }',
        '',
        '  float radial = length(pos.xz) + pos.y * 0.28 - 0.52;',
        '  float step_dist = 0.01 + abs(radial) / 7.0;',
        '  depth += step_dist;',
        '  glow += (sin(depth / 2.8 + palette) + 1.1) / step_dist;',
        '}',
        '',
        'color = tanh(glow / 920.0);',
      ].join('\n'),
    },
  };

  var GLSL_KW = {
    for: 1, if: 1, else: 1, return: 1, break: 1, continue: 1, const: 1,
    uniform: 1, in: 1, out: 1, inout: 1, struct: 1, void: 1, while: 1,
    do: 1, true: 1, false: 1, precision: 1, highp: 1, mediump: 1, lowp: 1,
  };
  var GLSL_TYPE = {
    float: 1, int: 1, uint: 1, bool: 1,
    vec2: 1, vec3: 1, vec4: 1,
    ivec2: 1, ivec3: 1, ivec4: 1,
    uvec2: 1, uvec3: 1, uvec4: 1,
    bvec2: 1, bvec3: 1, bvec4: 1,
    mat2: 1, mat3: 1, mat4: 1,
  };
  var GLSL_BIND = {
    frag_xy: 1, resolution: 1, time: 1, color: 1, gl_FragCoord: 1, u_res: 1, u_time: 1,
  };
  var GLSL_MULTI_OPS = ['+=', '-=', '*=', '/=', '++', '--', '<=', '>=', '==', '!=', '&&', '||'];
  var GLSL_SINGLE_OPS = { '+': 1, '-': 1, '*': 1, '/': 1, '=': 1, '<': 1, '>': 1, '!': 1, '%': 1, '?': 1, ':': 1 };
  var GLSL_PUNCS = { '(': 1, ')': 1, '{': 1, '}': 1, '[': 1, ']': 1, ',': 1, ';': 1, '.': 1 };

  function escHtml(s) {
    return s
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function spanTok(cls, text) {
    return '<span class="' + cls + '">' + escHtml(text) + '</span>';
  }

  function isDigit(ch) {
    return ch >= '0' && ch <= '9';
  }

  function highlightGlsl(source) {
    var src = String(source || '');
    var out = '';
    var i = 0;
    var n = src.length;

    while (i < n) {
      var ch = src[i];

      if (ch === ' ' || ch === '\t' || ch === '\r' || ch === '\n') {
        out += ch;
        i++;
        continue;
      }

      if (ch === '/' && src[i + 1] === '/') {
        var end = src.indexOf('\n', i);
        if (end === -1) end = n;
        out += spanTok('hl-com', src.slice(i, end));
        i = end;
        continue;
      }

      if (ch === '/' && src[i + 1] === '*') {
        var endB = src.indexOf('*/', i + 2);
        endB = endB === -1 ? n : endB + 2;
        out += spanTok('hl-com', src.slice(i, endB));
        i = endB;
        continue;
      }

      if (isDigit(ch) || (ch === '.' && i + 1 < n && isDigit(src[i + 1]))) {
        var j = i;
        if (ch === '.') j++;
        while (j < n && isDigit(src[j])) j++;
        if (ch !== '.' && src[j] === '.') {
          j++;
          while (j < n && isDigit(src[j])) j++;
        }
        if ((src[j] === 'e' || src[j] === 'E') && j + 1 < n) {
          var k = j + 1;
          if (src[k] === '+' || src[k] === '-') k++;
          if (k < n && isDigit(src[k])) {
            while (k < n && isDigit(src[k])) k++;
            j = k;
          }
        }
        if (src[j] === 'f' || src[j] === 'F' || src[j] === 'u' || src[j] === 'U') j++;
        out += spanTok('hl-num', src.slice(i, j));
        i = j;
        continue;
      }

      if ((ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || ch === '_') {
        var w = i + 1;
        while (
          w < n &&
          ((src[w] >= 'a' && src[w] <= 'z') ||
            (src[w] >= 'A' && src[w] <= 'Z') ||
            isDigit(src[w]) ||
            src[w] === '_')
        ) {
          w++;
        }
        var word = src.slice(i, w);
        if (GLSL_KW[word]) {
          out += spanTok('hl-kw', word);
        } else if (GLSL_TYPE[word]) {
          out += spanTok('hl-type', word);
        } else if (GLSL_BIND[word]) {
          out += spanTok('hl-bind', word);
        } else if (src[w] === '(') {
          out += spanTok('hl-fn', word);
        } else {
          out += spanTok('hl-id', word);
        }
        i = w;
        continue;
      }

      var matchedOp = '';
      for (var o = 0; o < GLSL_MULTI_OPS.length; o++) {
        if (src.slice(i, i + GLSL_MULTI_OPS[o].length) === GLSL_MULTI_OPS[o]) {
          matchedOp = GLSL_MULTI_OPS[o];
          break;
        }
      }
      if (matchedOp) {
        out += spanTok('hl-op', matchedOp);
        i += matchedOp.length;
        continue;
      }

      if (GLSL_SINGLE_OPS[ch]) {
        out += spanTok('hl-op', ch);
        i++;
        continue;
      }

      if (GLSL_PUNCS[ch]) {
        out += spanTok('hl-punc', ch);
        i++;
        continue;
      }

      out += escHtml(ch);
      i++;
    }

    return out + '\n';
  }

  var VERT_SRC = [
    '#version 300 es',
    'void main() {',
    '  vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);',
    '  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);',
    '}',
  ].join('\n');

  var FRAG_HEADER = [
    '#version 300 es',
    'precision highp float;',
    'uniform vec2 u_res;',
    'uniform float u_time;',
    'out vec4 fragColor;',
    'void main() {',
    '  vec2 resolution = u_res;',
    '  vec2 frag_xy = gl_FragCoord.xy;',
    '  float time = u_time;',
    '  vec3 color = vec3(0.0);',
    '  vec4 FC = gl_FragCoord;',
    '  vec3 r = vec3(u_res, 1.0);',
    '  float t = u_time;',
    '  vec4 o = vec4(0.0);',
    '  int _vg = 0;',
  ].join('\n');

  var HEADER_LINES = FRAG_HEADER.split('\n').length;

  var FRAG_FOOTER = [
    '  vec3 out_rgb = dot(color, color) > 0.0 ? color : o.rgb;',
    '  fragColor = vec4(clamp(out_rgb, 0.0, 1.0), 1.0);',
    '}',
  ].join('\n');

  function stripCommentsForScan(src) {
    return src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/[^\n]*/g, '');
  }

  // Safely instrument every for(...) loop with a bounded pixel fuel guard
  // so partial edits mid-keystroke can never stall the browser GPU.
  function guardShaderBody(raw) {
    var src = String(raw || '');
    if (!src.trim()) {
      return { ok: false, error: 'Shader body is empty.' };
    }
    var scan = stripCommentsForScan(src);
    if (/\bwhile\s*\(/.test(scan) || /\bdo\s*\{/.test(scan)) {
      return {
        ok: false,
        error: 'Safety guard: use bounded for(...) loops instead of while/do loops.',
      };
    }

    var normalized = src.replace(
      /for\s*\(\s*float\s+i\s*,\s*z\s*,\s*d\s*,\s*j\s*;/g,
      'for(float i=0.,z=0.,d=0.,j=0.;'
    );

    var out = '';
    var idx = 0;
    var n = normalized.length;
    var loopCount = 0;

    while (idx < n) {
      if (normalized[idx] === '/' && normalized[idx + 1] === '/') {
        var nl = normalized.indexOf('\n', idx);
        if (nl === -1) {
          out += normalized.slice(idx);
          break;
        }
        out += normalized.slice(idx, nl + 1);
        idx = nl + 1;
        continue;
      }
      if (normalized[idx] === '/' && normalized[idx + 1] === '*') {
        var endC = normalized.indexOf('*/', idx + 2);
        if (endC === -1) {
          out += normalized.slice(idx);
          break;
        }
        out += normalized.slice(idx, endC + 2);
        idx = endC + 2;
        continue;
      }

      if (
        normalized[idx] === 'f' &&
        normalized.slice(idx, idx + 3) === 'for' &&
        (idx === 0 || !/[A-Za-z0-9_]/.test(normalized[idx - 1])) &&
        !/[A-Za-z0-9_]/.test(normalized[idx + 3] || '')
      ) {
        var j = idx + 3;
        while (j < n && /\s/.test(normalized[j])) j++;
        if (normalized[j] === '(') {
          var depth = 0;
          var k = j;
          var semi1 = -1;
          var semi2 = -1;
          while (k < n) {
            var ch = normalized[k];
            if (ch === '(') depth++;
            else if (ch === ')') {
              depth--;
              if (depth === 0) break;
            } else if (ch === ';' && depth === 1) {
              if (semi1 === -1) semi1 = k;
              else if (semi2 === -1) semi2 = k;
            }
            k++;
          }
          if (depth === 0 && semi1 !== -1 && semi2 !== -1) {
            loopCount++;
            if (loopCount > 4) {
              return {
                ok: false,
                error: 'Safety guard: keep shader snippets to at most 4 bounded for-loops.',
              };
            }
            var initPart = normalized.slice(j + 1, semi1);
            var condPart = normalized.slice(semi1 + 1, semi2).trim();
            var stepPart = normalized.slice(semi2 + 1, k);
            var guardedCond = condPart
              ? '(' + condPart + ') && (++_vg <= 400)'
              : '(++_vg <= 400)';
            out += 'for(' + initPart + '; ' + guardedCond + '; ' + stepPart + ')';
            idx = k + 1;
            continue;
          }
        }
      }

      out += normalized[idx];
      idx++;
    }

    return { ok: true, code: out };
  }

  function formatGlError(log) {
    if (!log) return 'Shader compilation failed.';
    var lines = String(log)
      .split('\n')
      .map(function (l) {
        return l.trim();
      })
      .filter(Boolean);
    var mapped = lines.slice(0, 2).map(function (line) {
      return line.replace(/ERROR:\s*\d+:(\d+):/g, function (_, num) {
        var userLine = Math.max(1, parseInt(num, 10) - HEADER_LINES);
        return 'Line ' + userLine + ':';
      });
    });
    return mapped.join(' ');
  }

  function initShaderCard(root) {
    if (!root || root.dataset.shaderInit === '1') return;
    root.dataset.shaderInit = '1';

    var canvas = root.querySelector('[data-shader-canvas]');
    var textarea = root.querySelector('[data-shader-editor]');
    var highlightCode = root.querySelector('[data-shader-highlight]');
    var highlightPre = highlightCode ? highlightCode.parentElement : null;
    var statusEl = root.querySelector('[data-shader-status]');
    var errorEl = root.querySelector('[data-shader-error]');
    var fpsEl = root.querySelector('[data-shader-fps]');
    var toggleBtn = root.querySelector('[data-shader-toggle]');
    var resetBtn = root.querySelector('[data-shader-reset]');
    var presetBtns = Array.prototype.slice.call(root.querySelectorAll('[data-shader-preset]'));
    var fallbackEl = root.querySelector('[data-shader-fallback]');
    var attrPrefixEl = root.querySelector('[data-shader-attribution-prefix]');
    var attrSuffixEl = root.querySelector('[data-shader-attribution-suffix]');

    if (!canvas || !textarea) return;

    function syncHighlight() {
      if (highlightCode) {
        highlightCode.innerHTML = highlightGlsl(textarea.value);
      }
      if (highlightPre) {
        highlightPre.scrollTop = textarea.scrollTop;
        highlightPre.scrollLeft = textarea.scrollLeft;
      }
    }

    textarea.addEventListener('scroll', function () {
      if (highlightPre) {
        highlightPre.scrollTop = textarea.scrollTop;
        highlightPre.scrollLeft = textarea.scrollLeft;
      }
    }, { passive: true });

    // Keep the still until the first interaction.
    var gl = null;
    var vertShader = null;
    var program = null;
    var uResLoc = null;
    var uTimeLoc = null;
    var activePreset = 'original';
    var playing = false;
    var inView = !('IntersectionObserver' in window);
    var needsResize = true;
    var simTime = 2.4;
    var lastFrameMs = 0;
    var rafId = 0;
    var fpsFrames = 0;
    var fpsLastMs = performance.now();
    var compileTimer = 0;

    function resizeCanvas() {
      var rect = canvas.getBoundingClientRect();
      // The raymarcher runs 50 steps per pixel. Bound the drawing buffer
      // independently of display density and keep the CSS aspect ratio.
      var dpr = Math.min(1, 540 / rect.width, 480 / rect.height);
      var w = Math.max(320, Math.round((rect.width || 640) * dpr));
      var h = Math.max(240, Math.round((rect.height || 460) * dpr));
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      gl.viewport(0, 0, canvas.width, canvas.height);
    }

    function drawFrame() {
      if (!program || !inView || document.hidden) return;
      if (needsResize) {
        resizeCanvas();
        needsResize = false;
      }
      gl.useProgram(program);
      gl.uniform2f(uResLoc, canvas.width, canvas.height);
      gl.uniform1f(uTimeLoc, simTime);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    }

    function setError(msg) {
      root.dataset.shaderState = 'error';
      if (statusEl) statusEl.textContent = 'Compile error (holding last good frame)';
      if (errorEl) {
        errorEl.textContent = msg;
        errorEl.hidden = false;
      }
    }

    function clearError(compileMs) {
      root.dataset.shaderState = 'ok';
      if (statusEl) {
        statusEl.textContent = 'WebGL2 · compiled in ' + compileMs.toFixed(1) + ' ms';
      }
      if (errorEl) {
        errorEl.textContent = '';
        errorEl.hidden = true;
      }
    }

    function compileBody(bodyText) {
      var t0 = performance.now();
      var guarded = guardShaderBody(bodyText);
      if (!guarded.ok) {
        setError(guarded.error);
        return false;
      }

      if (!gl) {
        gl = canvas.getContext('webgl2', {
          alpha: false, antialias: false, depth: false, stencil: false,
        });
        if (!gl) {
          if (fallbackEl) fallbackEl.hidden = false;
          if (statusEl) statusEl.textContent = 'WebGL2 unavailable in this browser';
          root.dataset.shaderState = 'error';
          return false;
        }
        vertShader = gl.createShader(gl.VERTEX_SHADER);
        gl.shaderSource(vertShader, VERT_SRC);
        gl.compileShader(vertShader);
        if (!gl.getShaderParameter(vertShader, gl.COMPILE_STATUS)) {
          if (statusEl) statusEl.textContent = 'Vertex shader init failed';
          return false;
        }
      }
      var fragSrc = FRAG_HEADER + '\n' + guarded.code + '\n' + FRAG_FOOTER;
      var fs = gl.createShader(gl.FRAGMENT_SHADER);
      gl.shaderSource(fs, fragSrc);
      gl.compileShader(fs);
      if (!gl.getShaderParameter(fs, gl.COMPILE_STATUS)) {
        var log = gl.getShaderInfoLog(fs);
        gl.deleteShader(fs);
        setError(formatGlError(log));
        return false;
      }

      var nextProg = gl.createProgram();
      gl.attachShader(nextProg, vertShader);
      gl.attachShader(nextProg, fs);
      gl.linkProgram(nextProg);
      gl.deleteShader(fs);

      if (!gl.getProgramParameter(nextProg, gl.LINK_STATUS)) {
        var plog = gl.getProgramInfoLog(nextProg);
        gl.deleteProgram(nextProg);
        setError(plog || 'Shader link failed.');
        return false;
      }

      if (program) gl.deleteProgram(program);
      program = nextProg;
      uResLoc = gl.getUniformLocation(program, 'u_res');
      uTimeLoc = gl.getUniformLocation(program, 'u_time');

      var elapsed = Math.max(0.1, performance.now() - t0);
      clearError(elapsed);
      drawFrame();
      return true;
    }

    function updateToggleUi() {
      root.toggleAttribute('data-playing', playing);
      if (!toggleBtn) return;
      toggleBtn.setAttribute('aria-pressed', playing ? 'true' : 'false');
      toggleBtn.textContent = playing ? 'Pause' : 'Play';
    }

    function updateAttribution(prefix, suffix) {
      if (attrPrefixEl) attrPrefixEl.textContent = prefix;
      if (attrSuffixEl) attrSuffixEl.textContent = suffix;
    }

    function setPreset(key) {
      var preset = PRESETS[key];
      if (!preset) return;
      activePreset = key;
      textarea.value = preset.code;
      syncHighlight();
      updateAttribution(preset.prefix, preset.suffix);
      presetBtns.forEach(function (btn) {
        var isOn = btn.dataset.shaderPreset === key;
        btn.setAttribute('aria-pressed', isOn ? 'true' : 'false');
        btn.classList.toggle('is-active', isOn);
      });
      // Let the button and editor paint before compiling the new program.
      clearTimeout(compileTimer);
      compileTimer = setTimeout(function () {
        compileTimer = 0;
        compileBody(preset.code);
      }, 50);
    }

    function tick(now) {
      rafId = 0;
      if (!playing || !inView) return;
      if (lastFrameMs === 0) lastFrameMs = now;
      var dt = Math.min(0.05, Math.max(0, (now - lastFrameMs) / 1000));
      lastFrameMs = now;
      simTime += dt;
      drawFrame();

      fpsFrames++;
      if (now - fpsLastMs >= 450) {
        var fps = Math.round((fpsFrames * 1000) / (now - fpsLastMs));
        if (fpsEl) fpsEl.textContent = fps + ' fps';
        fpsFrames = 0;
        fpsLastMs = now;
      }

      rafId = requestAnimationFrame(tick);
    }

    function ensureLoop() {
      var visible = inView && !document.hidden;
      root.toggleAttribute('data-pulse', visible && !playing);
      if ((!playing || !visible) && rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
      if (playing && visible && !rafId) {
        lastFrameMs = 0;
        fpsFrames = 0;
        fpsLastMs = performance.now();
        rafId = requestAnimationFrame(tick);
      }
    }

    function start() {
      if (playing) return;
      // A preset or reset click may already have queued a compile.
      if (compileTimer || !program) {
        clearTimeout(compileTimer);
        compileTimer = 0;
        if (!compileBody(textarea.value)) return;
      }
      playing = true;
      if (fpsEl) fpsEl.textContent = 'live';
      updateToggleUi();
      ensureLoop();
    }

    root.addEventListener('click', function (event) {
      if (event.target.closest('a')) return;
      if (!playing) {
        start();
        if (playing && toggleBtn && event.target.closest('.lsc-play')) {
          toggleBtn.focus({ preventScroll: true });
        }
      } else if (event.target.closest('[data-shader-toggle]')) {
        playing = false;
        if (fpsEl) fpsEl.textContent = 'paused';
        updateToggleUi();
        ensureLoop();
      }
    });

    textarea.addEventListener('focus', start);
    textarea.addEventListener('input', function () {
      syncHighlight();
      updateAttribution('Custom edit derived from', '.');
      presetBtns.forEach(function (btn) {
        btn.setAttribute('aria-pressed', 'false');
        btn.classList.remove('is-active');
      });
      if (compileTimer) clearTimeout(compileTimer);
      compileTimer = setTimeout(function () {
        compileTimer = 0;
        compileBody(textarea.value);
      }, 90);
      start();
    });

    if (resetBtn) {
      resetBtn.addEventListener('click', function () {
        simTime = 2.4;
        setPreset('original');
      });
    }

    presetBtns.forEach(function (btn) {
      btn.addEventListener('click', function () {
        setPreset(btn.dataset.shaderPreset);
      });
    });

    function resize() {
      needsResize = true;
      drawFrame();
    }

    if ('ResizeObserver' in window) {
      var ro = new ResizeObserver(resize);
      ro.observe(canvas);
    } else {
      window.addEventListener('resize', resize);
    }

    if ('IntersectionObserver' in window) {
      var io = new IntersectionObserver(
        function (entries) {
          inView = entries.some(function (e) {
            return e.isIntersecting;
          });
          if (inView) drawFrame();
          ensureLoop();
        },
        { threshold: 0 }
      );
      io.observe(canvas);
    }
    document.addEventListener('visibilitychange', function () {
      if (!document.hidden) drawFrame();
      ensureLoop();
    });

    updateToggleUi();
    ensureLoop();

    // Expose lightweight handle for verification and external tweaks
    root.__shaderDemo = {
      compile: compileBody,
      setPreset: setPreset,
      drawFrame: drawFrame,
      getState: function () {
        return {
          state: root.dataset.shaderState,
          playing: playing,
          simTime: simTime,
          width: canvas.width,
          height: canvas.height,
        };
      },
    };
  }

  function boot() {
    var nodes = document.querySelectorAll('[data-live-shader]');
    for (var i = 0; i < nodes.length; i++) {
      initShaderCard(nodes[i]);
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
})();
