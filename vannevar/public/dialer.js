// Interactive Operator 0 Dialer behavior for /for/curious.
// Shared identically between vannevar/ and site/.
// Plays gentle DTMF tones on user keypad press and routes Dial 0 through
// vannevar://dial/0 with automatic browser fallback to https://app.vannevar.tech/#/dial/0.
(function () {
  'use strict';

  var DTMF = {
    '1': [697, 1209],
    '2': [697, 1336],
    '3': [697, 1477],
    '4': [770, 1209],
    '5': [770, 1336],
    '6': [770, 1477],
    '7': [852, 1209],
    '8': [852, 1336],
    '9': [852, 1477],
    '*': [941, 1209],
    '0': [941, 1336],
    '#': [941, 1477],
  };

  var audioCtx = null;

  function playTone(digit) {
    var pair = DTMF[digit];
    if (!pair) return;
    try {
      var Ctx = window.AudioContext || window.webkitAudioContext;
      if (!Ctx) return;
      if (!audioCtx) audioCtx = new Ctx();
      if (audioCtx.state === 'suspended') audioCtx.resume();
      var now = audioCtx.currentTime;
      var gain = audioCtx.createGain();
      gain.gain.setValueAtTime(0.06, now);
      gain.gain.exponentialRampToValueAtTime(0.0008, now + 0.14);
      gain.connect(audioCtx.destination);
      for (var i = 0; i < 2; i++) {
        var osc = audioCtx.createOscillator();
        osc.type = 'sine';
        osc.frequency.setValueAtTime(pair[i], now);
        osc.connect(gain);
        osc.start(now);
        osc.stop(now + 0.15);
      }
    } catch (_) {
      // Audio is purely optional tactile polish
    }
  }

  function initDialer(root) {
    if (!root || root.dataset.dialInit === '1') return;
    root.dataset.dialInit = '1';

    var displayEl = root.querySelector('[data-dial-display]');
    var hintEl = root.querySelector('[data-dial-hint]');
    var clearBtn = root.querySelector('[data-dial-clear]');
    var statusEl = root.querySelector('[data-dial-status]');
    var triggerBtn = root.querySelector('[data-dial-trigger]');
    var keyBtns = Array.prototype.slice.call(root.querySelectorAll('[data-dial-key]'));
    var modeBtns = Array.prototype.slice.call(root.querySelectorAll('[data-dial-mode]'));
    var presences = Array.prototype.slice.call(root.querySelectorAll('[data-dial-presence]'));

    var buffer = '0';

    function renderDisplay() {
      if (displayEl) displayEl.textContent = buffer || '0';
      if (hintEl) {
        if (buffer === '0') {
          hintEl.textContent = 'Operator 0 ready · press Dial 0';
        } else {
          hintEl.textContent = 'Direct line routes to Operator 0 · press Dial 0 or #';
        }
      }
    }

    function setMode(mode) {
      root.dataset.mode = mode;
      modeBtns.forEach(function (btn) {
        var on = btn.dataset.dialMode === mode;
        btn.classList.toggle('is-active', on);
        btn.setAttribute('aria-pressed', on ? 'true' : 'false');
      });
      presences.forEach(function (panel) {
        panel.hidden = panel.dataset.dialPresence !== mode;
      });
    }

    function launchOperatorZero() {
      playTone('0');
      var nativeUrl = (triggerBtn && triggerBtn.dataset.dialNative) || 'vannevar://dial/0';
      var webUrl = (triggerBtn && triggerBtn.dataset.dialWeb) || 'https://app.vannevar.tech/#/dial/0';

      if (statusEl) {
        statusEl.hidden = false;
        statusEl.innerHTML =
          'Dialing <strong>Operator 0</strong> via <code>vannevar://dial/0</code>… if the desktop or mobile app does not open, ' +
          '<a href="' + webUrl + '" target="_blank" rel="noopener">continue in browser</a>.';
      }

      var handedOff = false;
      function markHandedOff() {
        handedOff = true;
      }
      window.addEventListener('blur', markHandedOff, { once: true });
      document.addEventListener('visibilitychange', function onVis() {
        if (document.hidden) {
          handedOff = true;
          document.removeEventListener('visibilitychange', onVis);
        }
      });

      // Attempt native custom-scheme handoff via hidden iframe / location
      try {
        window.location.href = nativeUrl;
      } catch (_) {
        // Fallback timer below will handle browser launch
      }

      window.setTimeout(function () {
        if (!handedOff && !document.hidden) {
          window.open(webUrl, '_blank', 'noopener');
        }
      }, 750);
    }

    keyBtns.forEach(function (btn) {
      btn.addEventListener('click', function () {
        var digit = btn.dataset.dialKey || '0';
        playTone(digit);
        if (digit === '#') {
          launchOperatorZero();
          return;
        }
        if (digit === '*') {
          buffer = '0';
          renderDisplay();
          return;
        }
        if (buffer === '0' && digit !== '0') {
          buffer = digit;
        } else if (buffer.length < 10) {
          buffer = buffer === '0' && digit === '0' ? '0' : buffer + digit;
        }
        renderDisplay();
      });
    });

    if (clearBtn) {
      clearBtn.addEventListener('click', function () {
        buffer = '0';
        renderDisplay();
      });
    }

    if (triggerBtn) {
      triggerBtn.addEventListener('click', launchOperatorZero);
    }

    modeBtns.forEach(function (btn) {
      btn.addEventListener('click', function () {
        setMode(btn.dataset.dialMode || 'live');
      });
    });

    renderDisplay();
  }

  function boot() {
    var nodes = document.querySelectorAll('[data-operator-dialer]');
    for (var i = 0; i < nodes.length; i++) {
      initDialer(nodes[i]);
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
})();
