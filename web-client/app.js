(() => {
  'use strict';

  const STORAGE_TOKEN = 'slatelink_device_token';
  const STORAGE_DEVICE = 'slatelink_device_name';
  const STORAGE_MACROS = 'slatelink_custom_macros';
  const STORAGE_PREFS = 'slatelink_prefs';
  const FRAME_HEADER_LEN = 17;
  const TILE_HEADER_LEN = 21;
  const FRAME_LIVE_JPEG = 0x01;
  const FRAME_STATIC_PNG_444 = 0x02;
  const FRAME_LIVE_PNG = 0x04;
  const FRAME_AUDIO_PCM_I16 = 0x05;
  const FRAME_H264_NALU = 0x06;
  const FRAME_SHARPEN_TILE = 0x07;

  function isPhoneViewport() {
    return Math.min(window.screen?.width || window.innerWidth, window.screen?.height || window.innerHeight) <= 500;
  }

  function loadPrefs() {
    const isPhone = isPhoneViewport();
    const isPortrait = window.innerHeight > window.innerWidth;
    const defaults = {
      fitMode: 'contain',
      loupeEnabled: true,
      palmReject: true,
      inputMode: isPhone ? 'trackpad' : 'touch',
      splitMode: isPhone && isPortrait,
      qualityWidth: 1600,
      qualityFps: 60,
    };
    try {
      const parsed = JSON.parse(localStorage.getItem(STORAGE_PREFS) || '{}');
      if (!parsed || typeof parsed !== 'object') return defaults;
      return {
        fitMode: parsed.fitMode === 'cover' ? 'cover' : 'contain',
        loupeEnabled: typeof parsed.loupeEnabled === 'boolean' ? parsed.loupeEnabled : true,
        palmReject: typeof parsed.palmReject === 'boolean' ? parsed.palmReject : true,
        inputMode: parsed.inputMode === 'trackpad' ? 'trackpad' : (parsed.inputMode === 'touch' ? 'touch' : defaults.inputMode),
        splitMode: typeof parsed.splitMode === 'boolean' ? parsed.splitMode : defaults.splitMode,
        qualityWidth: [1280, 1600, 2240].includes(parsed.qualityWidth) ? parsed.qualityWidth : 1600,
        qualityFps: [15, 30, 60].includes(parsed.qualityFps) ? parsed.qualityFps : 60,
      };
    } catch {
      return defaults;
    }
  }

  function savePrefs() {
    try {
      localStorage.setItem(STORAGE_PREFS, JSON.stringify({
        fitMode: state.fitMode,
        loupeEnabled: state.loupeEnabled,
        palmReject: state.palmReject,
        inputMode: state.inputMode,
        splitMode: state.splitMode,
        qualityWidth: state.qualityWidth,
        qualityFps: state.qualityFps,
      }));
    } catch {}
  }

  function haptic(ms = 8) {
    try { navigator.vibrate?.(ms); } catch {}
  }

  const prefs = loadPrefs();
  let savedCustomMacros = [];
  try {
    const m = JSON.parse(localStorage.getItem(STORAGE_MACROS) || '[]');
    if (Array.isArray(m)) savedCustomMacros = m;
  } catch {}

  const urlParams = new URLSearchParams(location.search);
  const state = {
    token: localStorage.getItem(STORAGE_TOKEN) || '',
    expectedFingerprint: (urlParams.get('fp') || '').trim().toLowerCase(),
    fingerprintMismatch: false,
    inputMode: prefs.inputMode, // 'touch' | 'trackpad'
    fitMode: prefs.fitMode,
    loupeEnabled: prefs.loupeEnabled,
    palmReject: prefs.palmReject,
    splitMode: prefs.splitMode,
    splitDragLocked: false,
    dockCollapsed: false,
    loupeRaf: null,
    qualityWidth: prefs.qualityWidth,
    qualityFps: prefs.qualityFps,
    eraserMode: false,
    sharpenEnabled: true,
    audioEnabled: false,
    muteLocalSpeakers: false,
    audioCtx: null,
    audioPlayTime: 0,
    videoDecoder: null,
    h264Configured: false,
    momentumRaf: null,
    momentumVx: 0,
    momentumVy: 0,
    clipboardEnabled: false,
    virtualDisplaySupported: true,
    virtualDisplayEnabled: false,
    displayPlacement: 'right',
    displayScalePreset: 'default',
    keepAwakeEnabled: false,
    flipH: false,
    flipV: false,
    isRotated90: false,
    paused: false,
    accessibilityTrusted: true,
    captureSource: 'synthetic_workspace',
    displayZoom: 1.0,
    panX: 0,
    panY: 0,
    activeMods: new Set(),
    lockedMods: new Set(),
    lastModTap: {},
    customMacros: savedCustomMacros,
    runningApps: [],
    activeSheet: null,
    lastFocusBeforeSheet: null,
    ws: null,
    wsOpenTimer: null,
    reconnectTimer: null,
    reconnectAttempt: 0,
    pingTimer: null,
    pollTimer: null,
    pendingReqId: null,
    pendingClientNonce: '',
    lastRxTime: 0,
    isDecoding: false,
    queuedFrame: null,
    hasReceivedFrame: false,
    fpsCount: 0,
    fpsLast: performance.now(),
    currentFps: 0,
    rttMs: null,
    inputRaf: null,
    pendingRelDx: 0,
    pendingRelDy: 0,
    pendingScrollDx: 0,
    pendingScrollDy: 0,
    pendingAbsMove: null,
    activePenPointerId: null,
    hintTimer: null,
    topPillTimer: null,
    wakeLock: null,
    trailLast: 0,
  };

  const $ = (id) => document.getElementById(id);
  const canvasCtxCache = new Map();

  function getFastCtx(canvas) {
    let ctx = canvasCtxCache.get(canvas.id);
    if (!ctx) {
      ctx = canvas.getContext('2d', { alpha: false, desynchronized: true }) || canvas.getContext('2d');
      canvasCtxCache.set(canvas.id, ctx);
    }
    return ctx;
  }

  // Tested by tests/input-mapper.test.mjs — keep signature & behavior verbatim.
  function computeContentRect(rect, natW, natH, fitMode, isRot) {
    const effW = isRot ? natH : natW;
    const effH = isRot ? natW : natH;
    const safeW = effW > 0 ? effW : 1;
    const safeH = effH > 0 ? effH : 1;
    const elemRatio = rect.width / Math.max(1, rect.height);
    const imgRatio = safeW / safeH;
    let contentW = rect.width;
    let contentH = rect.height;
    let offX = 0;
    let offY = 0;
    if (fitMode === 'cover') {
      if (elemRatio > imgRatio) {
        contentH = rect.width / imgRatio;
        offY = (rect.height - contentH) / 2;
      } else {
        contentW = rect.height * imgRatio;
        offX = (rect.width - contentW) / 2;
      }
    } else if (elemRatio > imgRatio) {
      contentW = rect.height * imgRatio;
      offX = (rect.width - contentW) / 2;
    } else {
      contentH = rect.width / imgRatio;
      offY = (rect.height - contentH) / 2;
    }
    return { left: rect.left + offX, top: rect.top + offY, width: contentW, height: contentH };
  }

  function mapClientToNorm(clientX, clientY) {
    const canvas = $('screen-canvas');
    const stage = $('live-stage');
    const rect = canvas.getBoundingClientRect();
    const isRot = stage.classList.contains('is-rotated-90');
    const cr = computeContentRect(rect, canvas.width || 800, canvas.height || 480, state.fitMode, isRot);
    let u = (clientX - cr.left) / Math.max(1, cr.width);
    let v = (clientY - cr.top) / Math.max(1, cr.height);
    if (isRot) {
      const nu = v;
      const nv = 1 - u;
      u = nu;
      v = nv;
    }
    if (state.flipH) u = 1 - u;
    if (state.flipV) v = 1 - v;
    return { x: Math.max(0, Math.min(1, u)), y: Math.max(0, Math.min(1, v)) };
  }

  // ==================== VISUAL FEEDBACK ====================
  function showToast(msg) {
    const el = $('toast');
    if (!el) return;
    el.textContent = msg;
    el.hidden = false;
    clearTimeout(el._t);
    el._t = setTimeout(() => { el.hidden = true; }, 2200);
  }

  function spawnRipple(x, y, isRight = false) {
    const layer = $('ripple-layer');
    const stage = $('live-stage');
    if (!layer || !stage) return;
    const sr = stage.getBoundingClientRect();
    const el = document.createElement('div');
    el.className = 'touch-ripple' + (isRight ? ' is-right' : '');
    el.style.left = `${x - sr.left}px`;
    el.style.top = `${y - sr.top}px`;
    layer.appendChild(el);
    setTimeout(() => el.remove(), 540);
  }

  function spawnTrailDot(x, y) {
    const now = performance.now();
    if (now - state.trailLast < 28) return;
    state.trailLast = now;
    const layer = $('ripple-layer');
    const stage = $('live-stage');
    if (!layer || !stage) return;
    const sr = stage.getBoundingClientRect();
    const dot = document.createElement('div');
    dot.className = 'trail-dot';
    dot.style.left = `${x - sr.left}px`;
    dot.style.top = `${y - sr.top}px`;
    layer.appendChild(dot);
    setTimeout(() => dot.remove(), 440);
  }

  function showTopPillBriefly() {
    const pill = $('top-pill');
    if (!pill) return;
    pill.classList.remove('is-dim');
    clearTimeout(state.topPillTimer);
    if (state.hasReceivedFrame) {
      state.topPillTimer = setTimeout(() => pill.classList.add('is-dim'), 4200);
    }
  }

  function setConnStatus(kind, label) {
    const dot = $('conn-dot');
    if (dot) dot.className = 'live-dot ' + (kind === 'ok' ? 'is-ok' : kind === 'warn' ? 'is-warn' : 'is-err');
    const txt = $('reconnect-text');
    if (kind === 'warn' && txt) txt.textContent = label;
  }

  function setPairBadge(kind, label) {
    const b = $('pair-state-badge');
    if (!b) return;
    b.textContent = label;
    b.className = 'status-badge' + (kind === 'ok' ? ' is-ok' : kind === 'warn' ? ' is-warn' : kind === 'err' ? ' is-err' : '');
  }

  // ==================== COALESCED INPUT ====================
  function flushCoalescedInput() {
    state.inputRaf = null;
    if (state.pendingAbsMove) {
      const ev = state.pendingAbsMove;
      state.pendingAbsMove = null;
      sendJsonRaw({ type: 'input', event: ev });
    }
    if (state.pendingRelDx !== 0 || state.pendingRelDy !== 0) {
      const dx = state.pendingRelDx;
      const dy = state.pendingRelDy;
      state.pendingRelDx = 0;
      state.pendingRelDy = 0;
      sendJsonRaw({ type: 'input', event: { kind: 'pointer_move_relative', dx, dy } });
    }
    if (state.pendingScrollDx !== 0 || state.pendingScrollDy !== 0) {
      const dx = state.pendingScrollDx;
      const dy = state.pendingScrollDy;
      state.pendingScrollDx = 0;
      state.pendingScrollDy = 0;
      sendJsonRaw({ type: 'input', event: { kind: 'scroll', dx, dy } });
    }
  }

  function scheduleInputFlush() {
    if (state.inputRaf === null) {
      state.inputRaf = requestAnimationFrame(flushCoalescedInput);
    }
  }

  function sendJsonRaw(obj) {
    if (state.ws && state.ws.readyState === WebSocket.OPEN) {
      state.ws.send(JSON.stringify(obj));
      return true;
    }
    return false;
  }

  function sendJson(obj) {
    if (!sendJsonRaw(obj)) showToast('Reconnecting to your Mac…');
  }

  function sendCaptureQualityHint() {
    const h264Supported = Boolean(window.isSecureContext && typeof window.VideoDecoder === 'function');
    sendJsonRaw({
      type: 'set_capture_quality',
      max_width: state.qualityWidth,
      max_fps: state.qualityFps,
      h264_supported: h264Supported,
    });
    sendClientViewport();
  }

  function sendClientViewport() {
    const w = Math.max(320, Math.round(window.innerWidth || screen.width || 1280));
    const h = Math.max(240, Math.round(window.innerHeight || screen.height || 720));
    const dpr = Math.max(1, Math.min(4, Number(window.devicePixelRatio) || 2));
    sendJsonRaw({
      type: 'set_client_viewport',
      width: w,
      height: h,
      dpr,
      orientation: h > w ? 'portrait' : 'landscape',
    });
  }

  function startScrollMomentum(vx, vy) {
    stopScrollMomentum();
    if (Math.hypot(vx, vy) < 1.2) return;
    state.momentumVx = Math.max(-42, Math.min(42, vx));
    state.momentumVy = Math.max(-42, Math.min(42, vy));
    let phase = 1; // 1 = began, 2 = changed, 3 = ended
    const step = () => {
      state.momentumVx *= 0.91;
      state.momentumVy *= 0.91;
      if (Math.hypot(state.momentumVx, state.momentumVy) < 0.35) {
        sendJsonRaw({ type: 'input', event: { kind: 'scroll', dx: 0, dy: 0, momentum_phase: 3 } });
        state.momentumRaf = null;
        return;
      }
      sendJsonRaw({
        type: 'input',
        event: { kind: 'scroll', dx: state.momentumVx, dy: state.momentumVy, momentum_phase: phase },
      });
      phase = 2;
      state.momentumRaf = requestAnimationFrame(step);
    };
    state.momentumRaf = requestAnimationFrame(step);
  }

  function stopScrollMomentum() {
    if (state.momentumRaf !== null) {
      cancelAnimationFrame(state.momentumRaf);
      state.momentumRaf = null;
    }
  }

  // ==================== PAIRING ====================
  function defaultDeviceName() {
    const ua = navigator.userAgent || '';
    if (/iPad/i.test(ua)) return 'iPad';
    if (/iPhone/i.test(ua)) return 'iPhone';
    if (/Android/i.test(ua)) return 'Android';
    if (/Macintosh/i.test(ua)) return 'Mac Browser';
    return 'Web Browser';
  }

  function randomNonce() {
    const arr = new Uint8Array(12);
    crypto.getRandomValues(arr);
    return Array.from(arr, (b) => b.toString(16).padStart(2, '0')).join('');
  }

  async function fetchHostInfo() {
    $('btn-retry-host').hidden = true;
    const controller = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const timer = controller ? setTimeout(() => controller.abort(), 5000) : null;
    try {
      const res = await fetch('/api/info', {
        cache: 'no-store',
        signal: controller ? controller.signal : undefined,
      });
      if (!res.ok) throw new Error('offline');
      const info = await res.json();
      const hostName = info.host_name || 'Local Mac';
      $('host-label').textContent = hostName;
      $('pair-host-name').textContent = hostName;
      $('top-pill-host').textContent = hostName;
      $('pair-fp').textContent = info.host_fingerprint || '—';
      const isUsb = info.bind_mode === 'usb_only_loopback';
      $('pair-bind-mode').textContent = isUsb ? 'USB-Only (127.0.0.1)' : 'Local Wi-Fi';
      $('pair-transport').textContent = isUsb ? 'USB-Only · Loopback' : 'Local Wi-Fi · Direct';
      const actualFp = String(info.host_fingerprint || '').toLowerCase();
      if (state.expectedFingerprint && actualFp && actualFp !== state.expectedFingerprint) {
        state.fingerprintMismatch = true;
        setPairBadge('err', 'Mismatch');
        $('pair-error').textContent = 'Host fingerprint does not match the QR code. Re-scan from your Mac.';
        $('pair-error').hidden = false;
        $('btn-pair').disabled = true;
      } else {
        setPairBadge('ok', 'Ready');
        $('btn-pair').disabled = false;
      }
    } catch {
      $('pair-host-name').textContent = 'Unreachable';
      setPairBadge('warn', 'Offline');
      $('btn-pair').disabled = false;
      $('btn-retry-host').hidden = false;
    } finally {
      if (timer) clearTimeout(timer);
    }
  }

  function resetPairingUI(msg) {
    clearInterval(state.pollTimer);
    state.pollTimer = null;
    state.pendingReqId = null;
    $('sas-box').hidden = true;
    $('btn-cancel-pair').hidden = true;
    $('btn-retry-pair').hidden = true;
    $('btn-pair').disabled = false;
    $('btn-pair').textContent = 'Request access';
    $('pair-error').hidden = true;
    if (msg) $('pair-status-copy').textContent = msg;
    setPairBadge('ok', 'Ready');
  }

  async function submitPairing(e) {
    e.preventDefault();
    if (state.fingerprintMismatch) return;
    const name = $('device-name').value.trim();
    if (!name) {
      $('pair-error').textContent = 'Please enter a device name.';
      $('pair-error').hidden = false;
      $('device-name').focus();
      return;
    }
    $('pair-error').hidden = true;
    $('btn-pair').disabled = true;
    $('btn-pair').textContent = 'Requesting…';
    setPairBadge('warn', 'Requesting…');
    const clientNonce = randomNonce();
    state.pendingClientNonce = clientNonce;
    const controller = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const timer = controller ? setTimeout(() => controller.abort(), 8000) : null;
    try {
      localStorage.setItem(STORAGE_DEVICE, name);
      const res = await fetch('/api/pair/request', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ device_name: name, client_nonce: clientNonce }),
        signal: controller ? controller.signal : undefined,
      });
      const data = await res.json();
      if (!res.ok) throw new Error(data.error || 'Pairing request failed');
      if (data.status === 'approved' && data.token) {
        completePairing(data.token);
        return;
      }
      state.pendingReqId = data.request_id;
      $('sas-code').textContent = data.sas_code;
      $('sas-box').hidden = false;
      $('btn-cancel-pair').hidden = false;
      $('btn-pair').textContent = 'Waiting…';
      $('pair-status-copy').textContent = 'Confirm these 6 digits match the prompt on your Mac, then tap Allow.';
      setPairBadge('warn', 'Confirm on Mac');
      pollPairing(data.request_id, clientNonce);
    } catch (err) {
      $('pair-error').textContent = err?.name === 'AbortError'
        ? 'Request timed out. Make sure SlateLink is open on your Mac.'
        : (err.message || 'Could not reach your Mac.');
      $('pair-error').hidden = false;
      $('btn-pair').disabled = false;
      $('btn-pair').textContent = 'Request access';
      $('btn-retry-pair').hidden = false;
      setPairBadge('err', 'Error');
    } finally {
      if (timer) clearTimeout(timer);
    }
  }

  function pollPairing(reqId, nonce) {
    clearInterval(state.pollTimer);
    let failures = 0;
    state.pollTimer = setInterval(async () => {
      try {
        const res = await fetch(`/api/pair/status?id=${encodeURIComponent(reqId)}&nonce=${encodeURIComponent(nonce)}`, { cache: 'no-store' });
        if (!res.ok) {
          failures += 1;
          if (failures >= 6) {
            clearInterval(state.pollTimer);
            state.pollTimer = null;
            resetPairingUI('Pairing request expired or host went offline. Try again.');
            setPairBadge('warn', 'Expired');
          }
          return;
        }
        failures = 0;
        const data = await res.json();
        if (data.status === 'approved' && data.token) {
          clearInterval(state.pollTimer);
          state.pollTimer = null;
          completePairing(data.token);
        } else if (data.status === 'rejected') {
          clearInterval(state.pollTimer);
          state.pollTimer = null;
          resetPairingUI('Request declined on your Mac. Try again when ready.');
          setPairBadge('err', 'Declined');
        }
      } catch {
        failures += 1;
        if (failures >= 6) {
          clearInterval(state.pollTimer);
          state.pollTimer = null;
          resetPairingUI('Lost contact with your Mac. Try again when it is ready.');
          setPairBadge('warn', 'Offline');
        }
      }
    }, 850);
  }

  function completePairing(token) {
    state.token = token;
    localStorage.setItem(STORAGE_TOKEN, token);
    if (location.search.includes('fp=') || location.search.includes('nonce=')) {
      history.replaceState({}, '', location.pathname);
    }
    enterWorkspace();
  }

  function enterWorkspace() {
    $('view-pair').hidden = true;
    $('view-workspace').hidden = false;
    $('stage-empty').hidden = false;
    setDockCollapsed(false);
    syncModeUI(false);
    syncAllToggles();
    syncNavActiveUI();
    connectWebSocket();
    acquireWakeLock();
    showTopPillBriefly();
  }

  function leaveWorkspace(message) {
    state.token = '';
    localStorage.removeItem(STORAGE_TOKEN);
    clearInterval(state.pingTimer);
    clearTimeout(state.reconnectTimer);
    clearTimeout(state.wsOpenTimer);
    state.wsOpenTimer = null;
    releaseWakeLock();
    if (state.ws) {
      try { state.ws.close(1000, 'disconnect'); } catch {}
      state.ws = null;
    }
    closeAllSheets();
    toggleKeyboard(false);
    stopAudioPlayback();
    setMoreMenuOpen(false);
    setDockCollapsed(false);
    state.hasReceivedFrame = false;
    state.currentFps = 0;
    state.rttMs = null;
    state.isRotated90 = false;
    $('live-stage').classList.remove('is-rotated-90');
    $('telemetry-readout').textContent = '-- ms · -- fps';
    $('sharp-badge').hidden = true;
    $('stage-empty').hidden = false;
    $('reconnect-banner').hidden = true;
    $('permission-banner').hidden = true;
    resetDisplayZoom();
    $('view-workspace').hidden = true;
    $('view-pair').hidden = false;
    resetPairingUI(message || 'Disconnected from your Mac.');
  }

  // ==================== WEBSOCKET ====================
  function connectWebSocket(force = false) {
    clearTimeout(state.reconnectTimer);
    clearTimeout(state.wsOpenTimer);
    if (!state.token) return;
    if (force && state.ws) {
      const old = state.ws;
      state.ws = null;
      try { old.close(); } catch {}
    }
    if (state.ws && (state.ws.readyState === WebSocket.CONNECTING || state.ws.readyState === WebSocket.OPEN)) return;

    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/ws?token=${encodeURIComponent(state.token)}`);
    ws.binaryType = 'arraybuffer';
    state.ws = ws;
    $('stage-empty-msg').textContent = 'Connecting to your Mac…';

    // Abort stalled handshakes after 5s so users are never stuck waiting silently.
    state.wsOpenTimer = setTimeout(() => {
      if (state.ws === ws && ws.readyState === WebSocket.CONNECTING) {
        $('stage-empty-msg').textContent = 'Still waiting for your Mac… Tap Retry or Back to pairing.';
        try { ws.close(); } catch {}
      }
    }, 5000);

    ws.onopen = () => {
      clearTimeout(state.wsOpenTimer);
      state.reconnectAttempt = 0;
      state.lastRxTime = performance.now();
      setConnStatus('ok', 'Connected');
      $('reconnect-banner').hidden = true;
      $('stage-empty-msg').textContent = 'Waiting for first frame…';
      sendJsonRaw({ type: 'set_surface', surface: 'display' });
      sendCaptureQualityHint();
      sendJsonRaw({ type: 'request_keyframe' });
      clearInterval(state.pingTimer);
      state.pingTimer = setInterval(() => {
        if (state.ws !== ws || ws.readyState !== WebSocket.OPEN) return;
        if (performance.now() - state.lastRxTime > 7000) {
          try { ws.close(); } catch {}
          return;
        }
        sendJsonRaw({ type: 'ping', client_ts_ms: performance.now() });
      }, 1500);
    };

    ws.onmessage = (ev) => {
      state.lastRxTime = performance.now();
      if (typeof ev.data === 'string') {
        try { handleServerMessage(JSON.parse(ev.data)); } catch {}
      } else if (ev.data instanceof ArrayBuffer) {
        handleBinaryFrame(ev.data);
      }
    };

    ws.onclose = (ev) => {
      clearTimeout(state.wsOpenTimer);
      clearInterval(state.pingTimer);
      if (state.ws !== ws) return;
      state.ws = null;
      if (!state.token) return;
      if (ev.code === 4001) {
        leaveWorkspace('This device was revoked on your Mac. Pair again to reconnect.');
        return;
      }
      setConnStatus('warn', 'Reconnecting to your Mac…');
      $('reconnect-banner').hidden = false;
      if (!state.hasReceivedFrame) {
        $('stage-empty-msg').textContent = 'Could not reach your Mac. Retrying…';
      }
      showTopPillBriefly();
      const delay = Math.min(4000, 400 * Math.pow(1.45, state.reconnectAttempt++));
      state.reconnectTimer = setTimeout(connectWebSocket, delay);
    };
  }

  function handleServerMessage(msg) {
    switch (msg.type) {
      case 'welcome':
        $('top-pill-host').textContent = msg.host_name || 'Mac';
        state.clipboardEnabled = Boolean(msg.clipboard_enabled);
        state.sharpenEnabled = Boolean(msg.static_sharpen_enabled);
        state.virtualDisplaySupported = msg.virtual_display_supported !== false;
        state.virtualDisplayEnabled = Boolean(msg.virtual_display_enabled);
        state.displayPlacement = msg.display_placement || 'right';
        state.displayScalePreset = msg.display_scale_preset || 'default';
        state.keepAwakeEnabled = Boolean(msg.keep_awake_enabled);
        state.audioEnabled = Boolean(msg.audio_stream_enabled);
        state.flipH = Boolean(msg.teleprompter_flip_h);
        state.flipV = Boolean(msg.teleprompter_flip_v);
        state.paused = Boolean(msg.paused);
        state.accessibilityTrusted = Boolean(msg.accessibility_trusted);
        if (Array.isArray(msg.running_apps)) renderRunningApps(msg.running_apps);
        if (msg.macro_deck) renderMacroDeck(msg.macro_deck);
        renderCaptureTargets(msg.capture_target, msg.windows);
        syncAllToggles();
        updatePermissionBanner();
        break;
      case 'pong':
        state.rttMs = Math.max(0, performance.now() - msg.client_ts_ms);
        $('telemetry-readout').textContent = `${state.rttMs.toFixed(0)} ms · ${state.currentFps} fps`;
        state.captureSource = msg.capture_source || state.captureSource;
        state.paused = Boolean(msg.paused);
        state.accessibilityTrusted = Boolean(msg.accessibility_trusted);
        updatePermissionBanner();
        break;
      case 'state_updated':
        state.clipboardEnabled = Boolean(msg.clipboard_enabled);
        state.sharpenEnabled = Boolean(msg.static_sharpen_enabled);
        state.virtualDisplayEnabled = Boolean(msg.virtual_display_enabled);
        state.displayPlacement = msg.display_placement || state.displayPlacement;
        state.displayScalePreset = msg.display_scale_preset || state.displayScalePreset;
        state.keepAwakeEnabled = Boolean(msg.keep_awake_enabled);
        if (typeof msg.audio_stream_enabled === 'boolean') state.audioEnabled = msg.audio_stream_enabled;
        if (typeof msg.mute_local_speakers === 'boolean') state.muteLocalSpeakers = msg.mute_local_speakers;
        if ([1280, 1600, 2240].includes(msg.capture_max_width)) state.qualityWidth = msg.capture_max_width;
        if ([15, 30, 60].includes(msg.capture_max_fps)) state.qualityFps = msg.capture_max_fps;
        state.flipH = Boolean(msg.teleprompter_flip_h);
        state.flipV = Boolean(msg.teleprompter_flip_v);
        state.paused = Boolean(msg.paused);
        syncAllToggles();
        updatePermissionBanner();
        break;
      case 'windows_updated':
        renderCaptureTargets(msg.capture_target, msg.windows);
        break;
      case 'running_apps_updated':
        renderRunningApps(msg.apps || []);
        break;
      case 'macro_deck_updated':
        renderMacroDeck(msg.macro_deck);
        break;
      case 'clipboard_value':
        if (!msg.enabled) {
          $('clipboard-status').textContent = msg.note || 'Enable clipboard sync first.';
          return;
        }
        if (typeof msg.text === 'string') {
          $('clipboard-box').value = msg.text;
          $('clipboard-char-count').textContent = `${msg.text.length} chars`;
        }
        if (msg.image_data_url) {
          const img = $('clip-image-preview');
          img.src = msg.image_data_url;
          img.hidden = false;
          $('btn-clear-clip-image').hidden = false;
        }
        $('clipboard-status').textContent = 'Fetched from Mac clipboard.';
        break;
      case 'notice':
        showToast(msg.message);
        break;
      case 'revoked':
        leaveWorkspace(msg.reason || 'Access revoked.');
        break;
    }
  }

  function updatePermissionBanner() {
    const banner = $('permission-banner');
    const txt = $('permission-banner-text');
    if (!state.accessibilityTrusted) {
      banner.hidden = false;
      txt.textContent = 'Grant Accessibility on your Mac to enable touch & keyboard control.';
    } else if (state.paused) {
      banner.hidden = false;
      txt.textContent = 'Screen sharing is paused on your Mac.';
    } else {
      banner.hidden = true;
    }
  }

  // ==================== FRAME & AUDIO DECODING ====================
  function ensureAudioContext() {
    if (!state.audioCtx) {
      const AC = window.AudioContext || window.webkitAudioContext;
      if (!AC) return null;
      state.audioCtx = new AC();
      state.audioPlayTime = 0;
    }
    if (state.audioCtx.state === 'suspended') {
      state.audioCtx.resume().catch(() => {});
    }
    return state.audioCtx;
  }

  function stopAudioPlayback() {
    state.audioEnabled = false;
    state.audioPlayTime = 0;
    if (state.audioCtx) {
      try { state.audioCtx.close(); } catch {}
      state.audioCtx = null;
    }
  }

  function handleAudioPacket(view, buf) {
    if (!state.audioEnabled) return;
    const ctx = ensureAudioContext();
    if (!ctx) return;
    const sampleRate = view.getUint32(1, false) || 24000;
    const channels = Math.max(1, Math.min(2, view.getUint32(5, false) || 1));
    const byteLen = buf.byteLength - FRAME_HEADER_LEN;
    const totalSamples = Math.floor(byteLen / 2);
    const frames = Math.floor(totalSamples / channels);
    if (frames <= 0) return;

    const pcmView = new DataView(buf, FRAME_HEADER_LEN, frames * channels * 2);
    const audioBuf = ctx.createBuffer(channels, frames, sampleRate);
    for (let c = 0; c < channels; c++) {
      const out = audioBuf.getChannelData(c);
      for (let i = 0; i < frames; i++) {
        out[i] = pcmView.getInt16((i * channels + c) * 2, true) / 32768;
      }
    }
    const src = ctx.createBufferSource();
    src.buffer = audioBuf;
    src.connect(ctx.destination);
    const now = ctx.currentTime;
    // Keep playback low-latency: reset if we underrun or drift > 240 ms behind live.
    if (state.audioPlayTime < now + 0.015 || state.audioPlayTime > now + 0.24) {
      state.audioPlayTime = now + 0.05;
    }
    src.start(state.audioPlayTime);
    state.audioPlayTime += audioBuf.duration;
  }

  function ensureH264Decoder(w, h) {
    if (!window.isSecureContext || typeof window.VideoDecoder !== 'function') return null;
    if (!state.videoDecoder) {
      try {
        state.videoDecoder = new VideoDecoder({
          output: (frame) => {
            const canvas = $('screen-canvas');
            if (canvas.width !== frame.displayWidth || canvas.height !== frame.displayHeight) {
              canvas.width = frame.displayWidth;
              canvas.height = frame.displayHeight;
            }
            const ctx = getFastCtx(canvas);
            ctx.drawImage(frame, 0, 0, canvas.width, canvas.height);
            frame.close();
            if (!state.hasReceivedFrame) {
              state.hasReceivedFrame = true;
              $('stage-empty').hidden = true;
              showTopPillBriefly();
            }
            state.fpsCount += 1;
            const now = performance.now();
            if (now - state.fpsLast >= 1000) {
              state.currentFps = Math.round((state.fpsCount * 1000) / (now - state.fpsLast));
              state.fpsCount = 0;
              state.fpsLast = now;
            }
          },
          error: () => {
            try { state.videoDecoder?.close(); } catch {}
            state.videoDecoder = null;
            state.h264Configured = false;
            sendJsonRaw({ type: 'set_capture_quality', max_width: state.qualityWidth, max_fps: state.qualityFps, h264_supported: false });
          },
        });
      } catch {
        return null;
      }
    }
    if (!state.h264Configured) {
      try {
        state.videoDecoder.configure({ codec: 'avc1.64002a', codedWidth: w, codedHeight: h, optimizeForLatency: true });
        state.h264Configured = true;
      } catch {
        return null;
      }
    }
    return state.videoDecoder;
  }

  function handleSharpenTile(view, buf) {
    if (buf.byteLength <= TILE_HEADER_LEN) return;
    const x = view.getUint16(1, false);
    const y = view.getUint16(3, false);
    const tw = view.getUint16(5, false);
    const th = view.getUint16(7, false);
    const fw = view.getUint16(9, false);
    const fh = view.getUint16(11, false);
    const pngBytes = new Uint8Array(buf, TILE_HEADER_LEN);
    const blob = new Blob([pngBytes], { type: 'image/png' });
    const composite = (src, closeFn) => {
      const canvas = $('screen-canvas');
      if (canvas.width === fw && canvas.height === fh) {
        getFastCtx(canvas).drawImage(src, x, y, tw, th);
        const sb = $('sharp-badge');
        if (sb) sb.hidden = false;
      }
      if (closeFn) closeFn();
    };
    if (typeof createImageBitmap === 'function') {
      createImageBitmap(blob).then((bm) => composite(bm, () => bm.close())).catch(() => {});
    }
  }

  function handleBinaryFrame(buf) {
    if (buf.byteLength <= FRAME_HEADER_LEN) return;
    const view = new DataView(buf);
    const frameType = view.getUint8(0);
    if (frameType === FRAME_AUDIO_PCM_I16) {
      handleAudioPacket(view, buf);
      return;
    }
    if (frameType === FRAME_SHARPEN_TILE) {
      handleSharpenTile(view, buf);
      return;
    }
    if (frameType === FRAME_H264_NALU && buf.byteLength > FRAME_HEADER_LEN + 1) {
      const w = view.getUint32(1, false);
      const h = view.getUint32(5, false);
      const isKey = (view.getUint8(17) & 1) === 1;
      const dec = ensureH264Decoder(w, h);
      if (dec && typeof EncodedVideoChunk === 'function') {
        try {
          dec.decode(new EncodedVideoChunk({
            type: isKey ? 'key' : 'delta',
            timestamp: performance.now() * 1000,
            data: new Uint8Array(buf, FRAME_HEADER_LEN + 1),
          }));
          const sb = $('sharp-badge');
          if (sb) sb.hidden = true;
        } catch {}
      }
      return;
    }
    if (frameType !== FRAME_LIVE_JPEG && frameType !== FRAME_STATIC_PNG_444 && frameType !== FRAME_LIVE_PNG) return;
    const payload = new Uint8Array(buf, FRAME_HEADER_LEN);
    const mime = frameType === FRAME_LIVE_JPEG ? 'image/jpeg' : 'image/png';
    state.queuedFrame = {
      blob: new Blob([payload], { type: mime }),
      isSharp: frameType === FRAME_STATIC_PNG_444,
    };
    drainFrameQueue();
  }

  function drainFrameQueue() {
    if (state.isDecoding || !state.queuedFrame) return;
    const item = state.queuedFrame;
    state.queuedFrame = null;
    state.isDecoding = true;
    const draw = (source, w, h, closeFn) => {
      const canvas = $('screen-canvas');
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      const ctx = getFastCtx(canvas);
      ctx.drawImage(source, 0, 0, w, h);
      if (closeFn) closeFn();
      if (!state.hasReceivedFrame) {
        state.hasReceivedFrame = true;
        $('stage-empty').hidden = true;
        showTopPillBriefly();
      }
      state.fpsCount += 1;
      const now = performance.now();
      if (now - state.fpsLast >= 1000) {
        state.currentFps = Math.round((state.fpsCount * 1000) / (now - state.fpsLast));
        state.fpsCount = 0;
        state.fpsLast = now;
      }
      const sb = $('sharp-badge');
      if (sb) sb.hidden = !item.isSharp;
      state.isDecoding = false;
      if (state.queuedFrame) drainFrameQueue();
    };

    if (typeof createImageBitmap === 'function') {
      createImageBitmap(item.blob)
        .then((bm) => draw(bm, bm.width, bm.height, () => bm.close()))
        .catch(() => { state.isDecoding = false; if (state.queuedFrame) drainFrameQueue(); });
    } else {
      const url = URL.createObjectURL(item.blob);
      const img = new Image();
      img.onload = () => draw(img, img.naturalWidth, img.naturalHeight, () => URL.revokeObjectURL(url));
      img.onerror = () => { URL.revokeObjectURL(url); state.isDecoding = false; };
      img.src = url;
    }
  }

  function applyDisplayTransform() {
    const canvas = $('screen-canvas');
    const sx = (state.flipH ? -1 : 1) * state.displayZoom;
    const sy = (state.flipV ? -1 : 1) * state.displayZoom;
    canvas.style.transform = `translate3d(${state.panX}px, ${state.panY}px, 0) scale(${sx}, ${sy})`;
    canvas.classList.toggle('is-cover', state.fitMode === 'cover');
    const rz = $('btn-reset-zoom');
    if (rz) rz.hidden = state.displayZoom <= 1.04;
    const qz = $('btn-quick-zoom');
    if (qz) {
      const zoomed = state.displayZoom > 1.08;
      qz.textContent = zoomed ? `${state.displayZoom.toFixed(1)}×` : '1×';
      qz.setAttribute('aria-pressed', String(zoomed));
    }
  }

  function syncVisualViewport() {
    const ws = $('view-workspace');
    if (!ws || !window.visualViewport) return;
    const vv = window.visualViewport;
    ws.style.height = `${Math.round(vv.height)}px`;
    ws.style.width = `${Math.round(vv.width)}px`;
    ws.style.transform = vv.offsetTop > 0 ? `translateY(${Math.round(vv.offsetTop)}px)` : '';
    window.scrollTo(0, 0);
  }

  function updateLoupeLens(clientX, clientY) {
    const loupe = $('touch-loupe');
    const screenCanvas = $('screen-canvas');
    const lens = $('loupe-canvas');
    if (!loupe || !screenCanvas || !lens || loupe.hidden) return;
    if (state.loupeRaf !== null) return;
    state.loupeRaf = requestAnimationFrame(() => {
      state.loupeRaf = null;
      const norm = mapClientToNorm(clientX, clientY);
      const srcX = norm.x * screenCanvas.width;
      const srcY = norm.y * screenCanvas.height;
      const patch = 38; // ~2.5x magnification into 96x96 lens
      const lctx = lens.getContext('2d');
      if (!lctx) return;
      lctx.clearRect(0, 0, lens.width, lens.height);
      lctx.imageSmoothingEnabled = false;
      lctx.drawImage(
        screenCanvas,
        Math.max(0, srcX - patch / 2),
        Math.max(0, srcY - patch / 2),
        patch,
        patch,
        0,
        0,
        lens.width,
        lens.height
      );
    });
  }

  function syncSplitModeUI() {
    const ws = $('view-workspace');
    const pad = $('split-trackpad');
    const isPortrait = window.innerHeight >= window.innerWidth;
    const active = Boolean(state.splitMode && isPortrait);
    ws?.classList.toggle('is-split-mode', active);
    if (pad) pad.hidden = !active;
    $('btn-more-split')?.setAttribute('aria-checked', String(state.splitMode));
    syncNavActiveUI();
  }

  function setupSplitTrackpad() {
    const surface = $('split-pad-surface');
    if (!surface) return;
    const pts = new Map();
    let lastMid = null;
    let lastVel = { x: 0, y: 0 };
    let lastTime = 0;
    let twoFingerTap = false;
    let startInfo = null;

    surface.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      if (!$('more-menu').hidden) setMoreMenuOpen(false);
      stopScrollMomentum();
      pts.set(e.pointerId, { x: e.clientX, y: e.clientY, sx: e.clientX, sy: e.clientY, t: performance.now() });
      try { surface.setPointerCapture(e.pointerId); } catch {}
      if (pts.size === 2) {
        twoFingerTap = true;
        const arr = Array.from(pts.values());
        lastMid = { x: (arr[0].x + arr[1].x) / 2, y: (arr[0].y + arr[1].y) / 2 };
        lastVel = { x: 0, y: 0 };
        lastTime = performance.now();
        return;
      }
      startInfo = { x: e.clientX, y: e.clientY, t: performance.now() };
      twoFingerTap = false;
    });

    surface.addEventListener('pointermove', (e) => {
      if (!pts.has(e.pointerId)) return;
      const prev = pts.get(e.pointerId);
      const dx = e.clientX - prev.x;
      const dy = e.clientY - prev.y;
      prev.x = e.clientX;
      prev.y = e.clientY;
      if (pts.size === 2) {
        const arr = Array.from(pts.values());
        const mid = { x: (arr[0].x + arr[1].x) / 2, y: (arr[0].y + arr[1].y) / 2 };
        if (lastMid) {
          if (Math.hypot(mid.x - lastMid.x, mid.y - lastMid.y) > 6) twoFingerTap = false;
          const sdx = (mid.x - lastMid.x) * 1.45;
          const sdy = (mid.y - lastMid.y) * 1.45;
          const now = performance.now();
          const dt = Math.max(8, now - (lastTime || now));
          lastVel = { x: (sdx / dt) * 16, y: (sdy / dt) * 16 };
          lastTime = now;
          state.pendingScrollDx += sdx;
          state.pendingScrollDy += sdy;
          scheduleInputFlush();
        }
        lastMid = mid;
        return;
      }
      state.pendingRelDx += dx * 1.5;
      state.pendingRelDy += dy * 1.5;
      scheduleInputFlush();
    });

    const onSplitEnd = (e) => {
      if (!pts.has(e.pointerId)) return;
      const p = pts.get(e.pointerId);
      pts.delete(e.pointerId);
      if (twoFingerTap && pts.size === 1) {
        twoFingerTap = false;
        haptic(14);
        sendJsonRaw({ type: 'input', event: { kind: 'right_click' } });
        return;
      }
      if (pts.size < 2) {
        if (lastMid && !twoFingerTap && Math.hypot(lastVel.x, lastVel.y) > 1.8) {
          startScrollMomentum(lastVel.x, lastVel.y);
        }
        lastMid = null;
        lastVel = { x: 0, y: 0 };
      }
      if (e.type === 'pointerup' && startInfo && Math.hypot(e.clientX - p.sx, e.clientY - p.sy) < 10 && (performance.now() - p.t) < 280) {
        haptic(8);
        sendJsonRaw({ type: 'input', event: { kind: 'click' } });
      }
    };
    surface.addEventListener('pointerup', onSplitEnd);
    surface.addEventListener('pointercancel', onSplitEnd);

    $('btn-split-left')?.addEventListener('click', () => {
      haptic(8);
      sendJsonRaw({ type: 'input', event: { kind: 'click' } });
    });
    $('btn-split-right')?.addEventListener('click', () => {
      haptic(14);
      sendJsonRaw({ type: 'input', event: { kind: 'right_click' } });
    });
    $('btn-split-drag')?.addEventListener('click', () => {
      state.splitDragLocked = !state.splitDragLocked;
      $('btn-split-drag').setAttribute('aria-pressed', String(state.splitDragLocked));
      haptic(10);
      sendJsonRaw({ type: 'input', event: { kind: state.splitDragLocked ? 'pointer_down' : 'pointer_up' } });
    });
    document.querySelectorAll('[data-split-key]').forEach((btn) => {
      btn.addEventListener('click', () => {
        haptic(6);
        const raw = btn.dataset.splitKey || '';
        if (raw.includes(':')) {
          const [mods, key] = raw.split(':');
          sendJsonRaw({ type: 'input', event: { kind: 'key_press', key, modifiers: mods.split(',') } });
        } else {
          sendJsonRaw({ type: 'input', event: { kind: 'key_press', key: raw, modifiers: [] } });
        }
      });
    });
    document.querySelectorAll('[data-split-action]').forEach((btn) => {
      btn.addEventListener('click', () => {
        haptic(10);
        sendJson({ type: 'system_action', action: btn.dataset.splitAction });
      });
    });
  }

  function resetDisplayZoom() {
    state.displayZoom = 1.0;
    state.panX = 0;
    state.panY = 0;
    applyDisplayTransform();
  }

  // ==================== UI SYNC ====================
  const SHEET_TITLES = {
    controls: 'Controls',
    apps: 'Apps & Shortcuts',
    displays: 'Displays',
    clipboard: 'Clipboard',
    files: 'Send Files',
  };

  function isSplitActiveNow() {
    return Boolean(state.splitMode && window.innerHeight >= window.innerWidth);
  }

  function setDockCollapsed(collapsed) {
    state.dockCollapsed = Boolean(collapsed);
    $('pill-dock')?.classList.toggle('is-collapsed', state.dockCollapsed);
    const restore = $('btn-dock-restore');
    if (restore) restore.hidden = !state.dockCollapsed;
  }

  function syncNavActiveUI() {
    const kbOpen = !$('kb-drawer')?.hidden;
    const moreOpen = !$('more-menu')?.hidden;
    const sheet = state.activeSheet;
    const splitActive = isSplitActiveNow();
    const isTrackpad = state.inputMode === 'trackpad';

    const modeKey = (kbOpen || moreOpen || sheet)
      ? null
      : (splitActive ? 'split' : (isTrackpad ? 'trackpad' : 'touch'));

    const btnTouch = $('btn-nav-touch');
    const btnCursor = $('btn-nav-cursor');
    const btnSplit = $('btn-nav-split');
    const btnKb = $('btn-dock-kb');
    const btnControls = $('btn-dock-controls');
    const btnApps = $('btn-dock-apps');
    const btnMore = $('btn-dock-more');

    if (btnTouch) {
      const on = modeKey === 'touch';
      btnTouch.classList.toggle('is-active', on);
      btnTouch.setAttribute('aria-pressed', String(on));
    }
    if (btnCursor) {
      const on = modeKey === 'trackpad';
      btnCursor.classList.toggle('is-active', on);
      btnCursor.setAttribute('aria-pressed', String(on));
    }
    if (btnSplit) {
      const on = modeKey === 'split';
      btnSplit.classList.toggle('is-active', on);
      btnSplit.setAttribute('aria-pressed', String(on));
    }
    if (btnKb) {
      btnKb.classList.toggle('is-active', kbOpen);
      btnKb.setAttribute('aria-pressed', String(kbOpen));
    }
    if (btnControls) {
      const on = sheet === 'controls';
      btnControls.classList.toggle('is-active', on);
      btnControls.setAttribute('aria-pressed', String(on));
    }
    if (btnApps) {
      const on = sheet === 'apps';
      btnApps.classList.toggle('is-active', on);
      btnApps.setAttribute('aria-pressed', String(on));
    }
    if (btnMore) {
      const sheetInMore = sheet === 'displays' || sheet === 'clipboard' || sheet === 'files';
      btnMore.classList.toggle('is-active', moreOpen || sheetInMore);
      btnMore.setAttribute('aria-expanded', String(moreOpen));
    }

    document.querySelectorAll('.sheet-tab-btn').forEach((btn) => {
      const on = btn.dataset.openSheet === sheet;
      btn.classList.toggle('is-active', on);
      if (on) btn.setAttribute('aria-current', 'page');
      else btn.removeAttribute('aria-current');
    });

    const chip = $('mode-indicator-chip');
    if (chip) chip.textContent = splitActive ? 'Split Pad' : (isTrackpad ? 'Trackpad' : 'Touch');
  }

  function syncModeUI(showHint) {
    const isTrackpad = state.inputMode === 'trackpad';
    const splitActive = isSplitActiveNow();
    $('live-stage').classList.toggle('is-trackpad-mode', isTrackpad && !splitActive);
    clearTimeout(state.hintTimer);
    if (showHint && isTrackpad && !splitActive) {
      $('trackpad-hint').hidden = false;
      state.hintTimer = setTimeout(() => { $('trackpad-hint').hidden = true; }, 3200);
    } else {
      $('trackpad-hint').hidden = true;
    }
    syncNavActiveUI();
    showTopPillBriefly();
  }

  function setMoreMenuOpen(open) {
    const willOpen = Boolean(open);
    if (willOpen) {
      setDockCollapsed(false);
      if (state.activeSheet) closeAllSheets();
      if (!$('kb-drawer').hidden) toggleKeyboard(false);
    }
    $('more-menu').hidden = !willOpen;
    syncNavActiveUI();
  }

  function syncFullscreenUI() {
    const isFull = Boolean(document.fullscreenElement);
    const label = $('label-fullscreen');
    if (label) label.textContent = isFull ? 'Exit Fullscreen' : 'Fullscreen';
    $('btn-more-fullscreen')?.classList.toggle('is-active', isFull);
  }

  function syncAllToggles() {
    $('toggle-second-display').checked = state.virtualDisplayEnabled;
    $('toggle-second-display').disabled = !state.virtualDisplaySupported;
    $('toggle-clipboard-sync').checked = state.clipboardEnabled;
    $('btn-keep-awake').setAttribute('aria-pressed', String(state.keepAwakeEnabled));
    $('btn-more-sharpen').setAttribute('aria-checked', String(state.sharpenEnabled));
    $('btn-more-sound').setAttribute('aria-checked', String(state.audioEnabled));
    $('btn-more-mute-local')?.setAttribute('aria-checked', String(state.muteLocalSpeakers));
    $('btn-more-loupe').setAttribute('aria-checked', String(state.loupeEnabled));
    $('btn-more-palm').setAttribute('aria-checked', String(state.palmReject));
    syncSplitModeUI();
    $('btn-more-rotate').classList.toggle('is-active', state.isRotated90);
    syncFullscreenUI();
    $('btn-fit-mode').setAttribute('aria-pressed', String(state.fitMode === 'cover'));
    $('btn-fit-mode').textContent = state.fitMode === 'cover' ? 'Fill screen' : 'Fit screen';
    $('btn-flip-h').setAttribute('aria-pressed', String(state.flipH));
    $('btn-flip-v').setAttribute('aria-pressed', String(state.flipV));
    $('btn-eraser-chip').setAttribute('aria-pressed', String(state.eraserMode));
    $('btn-eraser-chip').classList.toggle('is-on', state.eraserMode);

    document.querySelectorAll('[data-placement]').forEach((el) => {
      el.classList.toggle('is-selected', el.dataset.placement === state.displayPlacement);
    });
    document.querySelectorAll('[data-scale]').forEach((el) => {
      el.classList.toggle('is-active', el.dataset.scale === state.displayScalePreset);
    });
    document.querySelectorAll('[data-quality]').forEach((el) => {
      el.classList.toggle('is-active', Number(el.dataset.quality) === state.qualityWidth);
    });
    document.querySelectorAll('[data-fps]').forEach((el) => {
      el.classList.toggle('is-active', Number(el.dataset.fps) === state.qualityFps);
    });
    applyDisplayTransform();
  }

  const MOD_SYMBOLS = { cmd: '⌘', alt: '⌥', ctrl: '⌃', shift: '⇧' };

  function syncModifierUI() {
    document.querySelectorAll('.kb-mod').forEach((btn) => {
      const m = btn.dataset.mod;
      btn.setAttribute('aria-pressed', String(state.activeMods.has(m)));
      btn.classList.toggle('is-locked', state.lockedMods.has(m));
    });
    const modReadout = $('kb-active-mods');
    if (modReadout) {
      modReadout.textContent = Array.from(state.activeMods).map((m) => MOD_SYMBOLS[m] || m).join(' ');
    }
  }

  function toggleKeyboard(force) {
    const drawer = $('kb-drawer');
    const open = typeof force === 'boolean' ? force : drawer.hidden;
    if (open) {
      setDockCollapsed(false);
      if (!$('more-menu').hidden) $('more-menu').hidden = true;
      if (state.activeSheet) closeAllSheets();
      $('trackpad-hint').hidden = true;
    }
    drawer.hidden = !open;
    $('view-workspace')?.classList.toggle('is-kb-open', open);
    syncNavActiveUI();
  }

  function openSheet(name) {
    const wasOpen = Boolean(state.activeSheet);
    if (!name) return;
    setDockCollapsed(false);
    $('more-menu').hidden = true;
    if (!$('kb-drawer').hidden) {
      $('kb-drawer').hidden = true;
      $('view-workspace')?.classList.remove('is-kb-open');
    }
    document.querySelectorAll('.warm-sheet').forEach((s) => { s.hidden = true; });
    const target = $(`sheet-${name}`);
    if (!target) return;
    if (!wasOpen) {
      state.lastFocusBeforeSheet = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }
    const titleEl = $('sheet-shell-title');
    if (titleEl) titleEl.textContent = SHEET_TITLES[name] || 'Controls';
    $('sheet-backdrop').hidden = false;
    target.hidden = false;
    state.activeSheet = name;
    if (name === 'files') refreshFileList();
    syncNavActiveUI();
    if (!wasOpen) {
      requestAnimationFrame(() => {
        $('sheet-shell')?.querySelector('.sheet-done')?.focus({ preventScroll: true });
      });
    }
  }

  function closeAllSheets() {
    $('sheet-backdrop').hidden = true;
    document.querySelectorAll('.warm-sheet').forEach((s) => { s.hidden = true; });
    state.activeSheet = null;
    syncNavActiveUI();
    const prev = state.lastFocusBeforeSheet;
    state.lastFocusBeforeSheet = null;
    if (prev && typeof prev.focus === 'function' && !prev.hidden) {
      try { prev.focus({ preventScroll: true }); } catch {}
    }
  }

  // ==================== RENDERERS ====================
  function renderCaptureTargets(activeTarget, windows) {
    const sel = $('capture-target-select');
    if (!sel) return;
    const prev = activeTarget || sel.value || 'main';
    sel.innerHTML = '';
    const optMain = document.createElement('option');
    optMain.value = 'main'; optMain.textContent = 'Primary display';
    sel.appendChild(optMain);
    const optVirt = document.createElement('option');
    optVirt.value = 'virtual'; optVirt.textContent = 'Extended display';
    sel.appendChild(optVirt);
    if (Array.isArray(windows)) {
      windows.forEach((w) => {
        const o = document.createElement('option');
        o.value = w.id;
        o.textContent = `${w.app_name} — ${w.title}`;
        sel.appendChild(o);
      });
    }
    sel.value = prev;
  }

  function renderRunningApps(apps) {
    state.runningApps = apps;
    const list = $('running-apps-list');
    const empty = $('running-apps-empty');
    if (!list) return;
    list.innerHTML = '';
    if (!apps.length) {
      empty.hidden = false;
      return;
    }
    empty.hidden = true;
    apps.forEach((app) => {
      const row = document.createElement('div');
      row.className = 'app-row';
      const dot = document.createElement('span');
      dot.className = 'app-row-dot' + (app.is_active ? ' is-active' : '');
      const name = document.createElement('span');
      name.className = 'app-row-name';
      name.textContent = app.name;
      const btnSwitch = document.createElement('button');
      btnSwitch.type = 'button';
      btnSwitch.className = 'app-btn-switch';
      btnSwitch.textContent = app.is_active ? 'Active' : 'Switch';
      btnSwitch.addEventListener('click', () => {
        sendJson({ type: 'app_action', action: 'activate', bundle_id: app.bundle_id });
      });
      const btnQuit = document.createElement('button');
      btnQuit.type = 'button';
      btnQuit.className = 'app-btn-quit';
      btnQuit.textContent = 'Quit';
      btnQuit.addEventListener('click', () => {
        sendJson({ type: 'app_action', action: 'quit', bundle_id: app.bundle_id });
      });
      row.append(dot, name, btnSwitch, btnQuit);
      list.appendChild(row);
    });
  }

  function renderMacroDeck(deck) {
    if (!deck) return;
    $('deck-app-name').textContent = deck.app_name || 'macOS System';
    $('deck-source-tag').textContent = deck.source === 'ax_menu_bar' ? 'Live Menu' : 'Preset';
    const grid = $('macro-grid');
    grid.innerHTML = '';
    (deck.buttons || []).forEach((b) => {
      const tile = document.createElement('button');
      tile.type = 'button';
      tile.className = 'macro-tile';
      tile.innerHTML = `<strong></strong><span></span>`;
      tile.querySelector('strong').textContent = b.label;
      tile.querySelector('span').textContent = b.shortcut_hint || '';
      tile.addEventListener('click', () => sendJson({ type: 'run_macro', macro_id: b.id }));
      grid.appendChild(tile);
    });
  }

  function renderCustomMacros() {
    const wrap = $('custom-macro-grid');
    wrap.innerHTML = '';
    state.customMacros.forEach((m, idx) => {
      const pill = document.createElement('span');
      pill.className = 'custom-pill';
      const fire = document.createElement('button');
      fire.type = 'button';
      fire.textContent = `${m.label} (${m.raw})`;
      fire.addEventListener('click', () => {
        const parts = String(m.raw).toLowerCase().split('+').map((s) => s.trim()).filter(Boolean);
        const key = parts.pop() || '';
        if (!key) return;
        sendJson({ type: 'input', event: { kind: 'key_press', key, modifiers: parts } });
      });
      const rm = document.createElement('button');
      rm.type = 'button';
      rm.className = 'rm-btn';
      rm.textContent = '×';
      rm.setAttribute('aria-label', `Remove ${m.label}`);
      rm.addEventListener('click', () => {
        state.customMacros.splice(idx, 1);
        localStorage.setItem(STORAGE_MACROS, JSON.stringify(state.customMacros));
        renderCustomMacros();
      });
      pill.append(fire, rm);
      wrap.appendChild(pill);
    });
  }

  // ==================== LIVE INTERACTION (TOUCH + TRACKPAD + STYLUS) ====================
  function setupLiveStageInput() {
    const stage = $('live-stage');
    const loupe = $('touch-loupe');
    const pointers = new Map();
    let longPressTimer = null;
    let didLongPress = false;
    let startPos = null;
    let lastScrollMid = null;
    let lastScrollVel = { x: 0, y: 0 };
    let lastScrollTime = 0;
    let lastPinchDist = null;
    let threeFingerStart = null;
    let threeFingerTriggered = false;
    let dragActive = false;
    let lastTapTime = 0;
    let lastTapPos = null;
    let twoFingerTap = false;

    const clearLongPress = () => { clearTimeout(longPressTimer); longPressTimer = null; };

    stage.addEventListener('pointerdown', (e) => {
      if (e.target.closest('.pill-dock, .kb-drawer, .more-menu, .stylus-pill, .floating-banner, .quick-zoom-pill, .dock-restore-pill, .stage-empty, .sheet-backdrop, .warm-sheet, .split-trackpad')) return;
      stopScrollMomentum();
      if (!$('more-menu').hidden) setMoreMenuOpen(false);
      $('trackpad-hint').hidden = true;
      showTopPillBriefly();

      if (state.palmReject && e.pointerType === 'touch' && state.activePenPointerId !== null) return;
      if (e.pointerType === 'pen') {
        state.activePenPointerId = e.pointerId;
        $('stylus-pill').hidden = false;
      }

      pointers.set(e.pointerId, { x: e.clientX, y: e.clientY, sx: e.clientX, sy: e.clientY, t: performance.now(), type: e.pointerType });
      try { stage.setPointerCapture(e.pointerId); } catch {}

      if (pointers.size >= 3) {
        clearLongPress();
        twoFingerTap = false;
        const pts = Array.from(pointers.values());
        const cx = pts.reduce((a, p) => a + p.x, 0) / pts.length;
        const cy = pts.reduce((a, p) => a + p.y, 0) / pts.length;
        threeFingerStart = { x: cx, y: cy, count: pointers.size };
        threeFingerTriggered = false;
        return;
      }

      if (pointers.size === 2) {
        clearLongPress();
        twoFingerTap = true;
        const pts = Array.from(pointers.values());
        lastScrollMid = { x: (pts[0].x + pts[1].x) / 2, y: (pts[0].y + pts[1].y) / 2 };
        lastScrollVel = { x: 0, y: 0 };
        lastScrollTime = performance.now();
        lastPinchDist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        return;
      }

      startPos = { x: e.clientX, y: e.clientY, t: performance.now() };
      didLongPress = false;
      twoFingerTap = false;

      if (state.inputMode === 'touch') {
        if (e.pointerType === 'pen') {
          const pos = mapClientToNorm(e.clientX, e.clientY);
          const pressure = e.pressure || 0.7;
          $('pressure-val').textContent = pressure.toFixed(2);
          $('tilt-val').textContent = `${Math.round(e.tiltX || 0)}°, ${Math.round(e.tiltY || 0)}°`;
          sendJsonRaw({
            type: 'input',
            event: {
              kind: 'stylus_down', x: pos.x, y: pos.y, pressure,
              tilt_x: e.tiltX || 0, tilt_y: e.tiltY || 0, twist: e.twist || 0,
              is_eraser: state.eraserMode || e.button === 5, in_proximity: true,
            },
          });
          if (state.loupeEnabled) {
            const sr = stage.getBoundingClientRect();
            loupe.style.left = `${e.clientX - sr.left}px`;
            loupe.style.top = `${Math.max(48, e.clientY - sr.top - 52)}px`;
            loupe.hidden = false;
            updateLoupeLens(e.clientX, e.clientY);
          }
        } else {
          longPressTimer = setTimeout(() => {
            didLongPress = true;
            haptic(14);
            const pos = mapClientToNorm(e.clientX, e.clientY);
            spawnRipple(e.clientX, e.clientY, true);
            if (state.loupeEnabled) {
              const sr = stage.getBoundingClientRect();
              loupe.style.left = `${e.clientX - sr.left}px`;
              loupe.style.top = `${Math.max(48, e.clientY - sr.top - 52)}px`;
              loupe.hidden = false;
              updateLoupeLens(e.clientX, e.clientY);
              setTimeout(() => { loupe.hidden = true; }, 520);
            }
            sendJsonRaw({ type: 'input', event: { kind: 'pointer_move_absolute', x: pos.x, y: pos.y } });
            sendJsonRaw({ type: 'input', event: { kind: 'right_click', x: pos.x, y: pos.y } });
          }, 460);
        }
      } else {
        // Trackpad double-tap-and-hold to drag
        const now = performance.now();
        if (lastTapPos && (now - lastTapTime) < 280 && Math.hypot(e.clientX - lastTapPos.x, e.clientY - lastTapPos.y) < 28) {
          dragActive = true;
          sendJsonRaw({ type: 'input', event: { kind: 'pointer_down' } });
        }
      }
    });

    stage.addEventListener('pointermove', (e) => {
      if (!pointers.has(e.pointerId)) return;
      const prev = pointers.get(e.pointerId);
      const dx = e.clientX - prev.x;
      const dy = e.clientY - prev.y;
      prev.x = e.clientX;
      prev.y = e.clientY;

      if (pointers.size >= 3 && threeFingerStart && !threeFingerTriggered) {
        const pts = Array.from(pointers.values());
        const cx = pts.reduce((a, p) => a + p.x, 0) / pts.length;
        const cy = pts.reduce((a, p) => a + p.y, 0) / pts.length;
        const tdx = cx - threeFingerStart.x;
        const tdy = cy - threeFingerStart.y;
        if (Math.hypot(tdx, tdy) > 54) {
          threeFingerTriggered = true;
          if (Math.abs(tdy) > Math.abs(tdx)) {
            const g = tdy < 0 ? 'mission_control' : 'app_expose';
            sendJsonRaw({ type: 'input', event: { kind: 'gesture', gesture_name: g } });
            showToast(g === 'mission_control' ? 'Mission Control' : 'App Exposé');
          } else {
            const g = tdx < 0 ? 'space_right' : 'space_left';
            sendJsonRaw({ type: 'input', event: { kind: 'gesture', gesture_name: g } });
            showToast(g === 'space_right' ? 'Next Space' : 'Previous Space');
          }
        }
        return;
      }

      if (pointers.size === 2) {
        const pts = Array.from(pointers.values());
        const mid = { x: (pts[0].x + pts[1].x) / 2, y: (pts[0].y + pts[1].y) / 2 };
        const dist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        if (Math.hypot(mid.x - (lastScrollMid?.x || mid.x), mid.y - (lastScrollMid?.y || mid.y)) > 6) {
          twoFingerTap = false;
        }
        if (lastScrollMid) {
          const sdx = (mid.x - lastScrollMid.x) * 1.4;
          const sdy = (mid.y - lastScrollMid.y) * 1.4;
          const now = performance.now();
          const dt = Math.max(8, now - (lastScrollTime || now));
          lastScrollVel = { x: (sdx / dt) * 16, y: (sdy / dt) * 16 };
          lastScrollTime = now;
          state.pendingScrollDx += sdx;
          state.pendingScrollDy += sdy;
          scheduleInputFlush();
        }
        if (state.inputMode === 'touch' && lastPinchDist && Math.abs(dist - lastPinchDist) > 3) {
          state.displayZoom = Math.max(1.0, Math.min(3.5, state.displayZoom * (dist / lastPinchDist)));
          applyDisplayTransform();
        }
        lastScrollMid = mid;
        lastPinchDist = dist;
        return;
      }

      if (startPos && Math.hypot(e.clientX - startPos.x, e.clientY - startPos.y) > 8) {
        clearLongPress();
      }

      if (state.inputMode === 'trackpad') {
        state.pendingRelDx += dx * 1.35;
        state.pendingRelDy += dy * 1.35;
        scheduleInputFlush();
        spawnTrailDot(e.clientX, e.clientY);
      } else if (e.pointerType === 'pen') {
        const pos = mapClientToNorm(e.clientX, e.clientY);
        const pressure = e.pressure || 0.7;
        $('pressure-val').textContent = pressure.toFixed(2);
        $('tilt-val').textContent = `${Math.round(e.tiltX || 0)}°, ${Math.round(e.tiltY || 0)}°`;
        state.pendingAbsMove = {
          kind: 'stylus_move', x: pos.x, y: pos.y, pressure,
          tilt_x: e.tiltX || 0, tilt_y: e.tiltY || 0, twist: e.twist || 0,
          is_eraser: state.eraserMode || e.button === 5, in_proximity: true,
        };
        scheduleInputFlush();
        if (state.loupeEnabled) {
          const sr = stage.getBoundingClientRect();
          loupe.style.left = `${e.clientX - sr.left}px`;
          loupe.style.top = `${Math.max(48, e.clientY - sr.top - 52)}px`;
          updateLoupeLens(e.clientX, e.clientY);
        }
      } else if (state.displayZoom > 1.04) {
        state.panX += dx;
        state.panY += dy;
        applyDisplayTransform();
      }
    });

    function onEnd(e) {
      if (!pointers.has(e.pointerId)) return;
      const p = pointers.get(e.pointerId);
      pointers.delete(e.pointerId);
      clearLongPress();
      loupe.hidden = true;

      if (e.pointerType === 'pen') {
        state.activePenPointerId = null;
        const pos = mapClientToNorm(e.clientX, e.clientY);
        sendJsonRaw({ type: 'input', event: { kind: 'stylus_up', x: pos.x, y: pos.y, pressure: 0, twist: e.twist || 0, in_proximity: e.type !== 'pointercancel' && e.type !== 'pointerleave' } });
        return;
      }

      if (pointers.size < 3) {
        threeFingerStart = null;
        threeFingerTriggered = false;
      }

      if (twoFingerTap && pointers.size === 1) {
        twoFingerTap = false;
        spawnRipple(e.clientX, e.clientY, true);
        sendJsonRaw({ type: 'input', event: { kind: 'right_click' } });
        return;
      }

      if (pointers.size < 2) {
        if (lastScrollMid && !twoFingerTap && Math.hypot(lastScrollVel.x, lastScrollVel.y) > 1.8) {
          startScrollMomentum(lastScrollVel.x, lastScrollVel.y);
        }
        lastScrollMid = null;
        lastScrollVel = { x: 0, y: 0 };
        lastPinchDist = null;
      }

      if (dragActive && pointers.size === 0) {
        dragActive = false;
        sendJsonRaw({ type: 'input', event: { kind: 'pointer_up' } });
        return;
      }

      const moved = Math.hypot(e.clientX - p.sx, e.clientY - p.sy);
      const elapsed = performance.now() - p.t;
      if (e.type === 'pointerup' && !didLongPress && moved < 12 && elapsed < 320) {
        const now = performance.now();
        if (state.inputMode === 'touch') {
          const pos = mapClientToNorm(e.clientX, e.clientY);
          spawnRipple(e.clientX, e.clientY, false);
          sendJsonRaw({ type: 'input', event: { kind: 'pointer_move_absolute', x: pos.x, y: pos.y } });
          if (lastTapPos && (now - lastTapTime) < 300 && Math.hypot(e.clientX - lastTapPos.x, e.clientY - lastTapPos.y) < 28) {
            sendJsonRaw({ type: 'input', event: { kind: 'double_click', x: pos.x, y: pos.y } });
            lastTapPos = null;
          } else {
            sendJsonRaw({ type: 'input', event: { kind: 'click', x: pos.x, y: pos.y } });
            lastTapPos = { x: e.clientX, y: e.clientY };
            lastTapTime = now;
          }
        } else {
          spawnRipple(e.clientX, e.clientY, false);
          sendJsonRaw({ type: 'input', event: { kind: 'click' } });
          lastTapPos = { x: e.clientX, y: e.clientY };
          lastTapTime = now;
        }
      }
    }

    stage.addEventListener('pointerup', onEnd);
    stage.addEventListener('pointercancel', onEnd);
    stage.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      const pos = mapClientToNorm(e.clientX, e.clientY);
      sendJsonRaw({ type: 'input', event: { kind: 'pointer_move_absolute', x: pos.x, y: pos.y } });
      sendJsonRaw({ type: 'input', event: { kind: 'right_click', x: pos.x, y: pos.y } });
    });
    stage.addEventListener('wheel', (e) => {
      e.preventDefault();
      state.pendingScrollDx -= e.deltaX;
      state.pendingScrollDy -= e.deltaY;
      scheduleInputFlush();
    }, { passive: false });
  }

  // ==================== FILES & CLIPBOARD ====================
  function formatBytes(bytes) {
    const n = Number(bytes) || 0;
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
    return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  }

  async function refreshFileList() {
    if (!state.token) return;
    try {
      const res = await fetch('/api/files', { headers: { Authorization: `Bearer ${state.token}` } });
      if (!res.ok) return;
      const items = await res.json();
      const list = $('file-list');
      list.innerHTML = '';
      $('file-empty').hidden = items.length > 0;
      items.forEach((f) => {
        const li = document.createElement('li');
        li.innerHTML = `<span></span><span class="tabular"></span>`;
        li.children[0].textContent = f.filename;
        li.children[1].textContent = formatBytes(f.size_bytes);
        list.appendChild(li);
      });
    } catch {}
  }

  function uploadFile(file) {
    const xhr = new XMLHttpRequest();
    xhr.open('POST', `/api/files/upload?filename=${encodeURIComponent(file.name)}`);
    xhr.setRequestHeader('Authorization', `Bearer ${state.token}`);
    $('btn-pick-file').disabled = true;
    $('upload-progress-bar').style.width = '0%';
    $('upload-progress-pct').textContent = '0%';
    $('upload-progress-wrap').hidden = false;
    $('upload-status').textContent = `Sending ${file.name}…`;
    xhr.upload.onprogress = (ev) => {
      if (ev.lengthComputable) {
        const pct = Math.round((ev.loaded / ev.total) * 100);
        $('upload-progress-bar').style.width = `${pct}%`;
        $('upload-progress-pct').textContent = `${pct}%`;
      }
    };
    xhr.onload = () => {
      $('btn-pick-file').disabled = false;
      $('upload-status').textContent = xhr.status < 300 ? `Sent ${file.name}` : 'Upload failed';
      if (xhr.status < 300) {
        refreshFileList();
        showToast(`Sent ${file.name}`);
      } else {
        $('upload-progress-wrap').hidden = true;
      }
    };
    xhr.onerror = () => {
      $('btn-pick-file').disabled = false;
      $('upload-progress-wrap').hidden = true;
      $('upload-status').textContent = 'Upload failed — check connection.';
    };
    xhr.send(file);
  }

  async function acquireWakeLock() {
    if (!('wakeLock' in navigator) || !window.isSecureContext) return;
    try { state.wakeLock = await navigator.wakeLock.request('screen'); } catch {}
  }
  function releaseWakeLock() {
    if (state.wakeLock) { state.wakeLock.release().catch(() => {}); state.wakeLock = null; }
  }

  // ==================== WIRE CONTROLS ====================
  function wireControls() {
    $('device-name').value = localStorage.getItem(STORAGE_DEVICE) || defaultDeviceName();
    $('pair-form').addEventListener('submit', submitPairing);
    $('btn-cancel-pair').addEventListener('click', () => resetPairingUI('Request cancelled.'));
    $('btn-retry-pair').addEventListener('click', () => resetPairingUI());
    $('btn-retry-host').addEventListener('click', fetchHostInfo);
    $('btn-unpair').addEventListener('click', () => leaveWorkspace('Disconnected. Request access to reconnect.'));
    $('btn-reconnect-now').addEventListener('click', () => connectWebSocket(true));
    $('btn-empty-retry')?.addEventListener('click', () => connectWebSocket(true));
    $('btn-empty-disconnect')?.addEventListener('click', () => leaveWorkspace('Disconnected. Pair again to connect.'));

    // Persistent navigation bar / floating dock
    document.querySelectorAll('[data-nav-mode]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const target = btn.dataset.navMode;
        setDockCollapsed(false);
        $('more-menu').hidden = true;
        if (!$('kb-drawer').hidden) {
          $('kb-drawer').hidden = true;
          $('view-workspace')?.classList.remove('is-kb-open');
        }
        if (state.activeSheet) closeAllSheets();

        if (target === 'split') {
          state.splitMode = !isSplitActiveNow();
          savePrefs();
          syncSplitModeUI();
          syncModeUI(false);
          haptic(8);
          showToast(state.splitMode ? 'Split Trackpad on' : 'Split Trackpad off');
          return;
        }
        const wasDifferent = state.inputMode !== target || state.splitMode;
        state.splitMode = false;
        state.inputMode = target === 'trackpad' ? 'trackpad' : 'touch';
        savePrefs();
        syncSplitModeUI();
        syncModeUI(target === 'trackpad' && wasDifferent);
        haptic(6);
      });
    });
    $('btn-dock-kb').addEventListener('click', () => toggleKeyboard());
    $('btn-kb-hide').addEventListener('click', () => toggleKeyboard(false));
    $('btn-dock-more').addEventListener('click', () => {
      setMoreMenuOpen($('more-menu').hidden);
      $('trackpad-hint').hidden = true;
    });

    // Sheets open/close (dock buttons toggle; tab strip & More menu switch directly)
    document.querySelectorAll('[data-open-sheet]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const name = btn.dataset.openSheet;
        if (btn.classList.contains('dock-btn') && state.activeSheet === name) {
          closeAllSheets();
          return;
        }
        openSheet(name);
      });
    });
    document.querySelectorAll('[data-close-sheet]').forEach((btn) => {
      btn.addEventListener('click', closeAllSheets);
    });
    $('sheet-backdrop').addEventListener('click', (e) => {
      if (e.target === $('sheet-backdrop')) closeAllSheets();
    });

    // More menu options
    document.querySelectorAll('[data-quality]').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.qualityWidth = Number(btn.dataset.quality);
        savePrefs();
        sendCaptureQualityHint();
        syncAllToggles();
        showToast(`Quality: ${btn.textContent}`);
      });
    });
    document.querySelectorAll('[data-fps]').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.qualityFps = Number(btn.dataset.fps);
        savePrefs();
        sendCaptureQualityHint();
        syncAllToggles();
        showToast(`Frame rate: ${state.qualityFps} fps`);
      });
    });
    $('btn-more-sharpen').addEventListener('click', () => {
      state.sharpenEnabled = !state.sharpenEnabled;
      syncAllToggles();
      sendJson({ type: 'toggle_option', option: 'static_sharpen', enabled: state.sharpenEnabled });
    });
    $('btn-more-sound').addEventListener('click', () => {
      state.audioEnabled = !state.audioEnabled;
      if (state.audioEnabled) {
        if (!ensureAudioContext()) {
          state.audioEnabled = false;
          showToast('Web Audio unavailable in this browser.');
          return;
        }
      } else {
        state.audioPlayTime = 0;
      }
      syncAllToggles();
      sendJson({ type: 'toggle_option', option: 'audio_stream', enabled: state.audioEnabled });
      showToast(state.audioEnabled ? 'Mac Sound on' : 'Mac Sound off');
    });
    $('btn-more-mute-local')?.addEventListener('click', () => {
      state.muteLocalSpeakers = !state.muteLocalSpeakers;
      syncAllToggles();
      sendJson({ type: 'toggle_option', option: 'mute_local_speakers', enabled: state.muteLocalSpeakers });
      showToast(state.muteLocalSpeakers ? 'Mac speakers muted while streaming' : 'Mac speakers unmuted');
    });
    $('btn-more-loupe').addEventListener('click', () => {
      state.loupeEnabled = !state.loupeEnabled;
      savePrefs();
      syncAllToggles();
    });
    $('btn-more-palm').addEventListener('click', () => {
      state.palmReject = !state.palmReject;
      savePrefs();
      syncAllToggles();
    });
    $('btn-more-fullscreen').addEventListener('click', () => {
      setMoreMenuOpen(false);
      if (document.fullscreenElement) {
        document.exitFullscreen().catch(() => {});
      } else {
        const el = document.documentElement;
        const req = el.requestFullscreen?.({ keyboardLock: 'browser' });
        if (req && typeof req.catch === 'function') {
          req.catch(() => el.requestFullscreen?.().catch(() => showToast('Add to Home Screen for fullscreen on iOS.')));
        }
      }
    });
    document.addEventListener('fullscreenchange', syncFullscreenUI);
    $('btn-more-rotate').addEventListener('click', () => {
      state.isRotated90 = !state.isRotated90;
      $('live-stage').classList.toggle('is-rotated-90', state.isRotated90);
      resetDisplayZoom();
      syncAllToggles();
      setMoreMenuOpen(false);
      showToast(state.isRotated90 ? 'Rotated 90°' : 'Rotation reset');
    });

    // Stylus eraser toggle
    $('btn-eraser-chip').addEventListener('click', () => {
      state.eraserMode = !state.eraserMode;
      syncAllToggles();
    });

    // Displays sheet
    $('toggle-second-display').addEventListener('change', (e) => {
      state.virtualDisplayEnabled = e.target.checked;
      sendJson({ type: 'toggle_option', option: 'virtual_display', enabled: state.virtualDisplayEnabled });
      showToast(state.virtualDisplayEnabled ? 'Second Display enabled' : 'Second Display off');
    });
    document.querySelectorAll('[data-scale]').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.displayScalePreset = btn.dataset.scale;
        syncAllToggles();
        sendJson({ type: 'set_display_scale', scale_preset: state.displayScalePreset });
      });
    });
    document.querySelectorAll('[data-placement]').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.displayPlacement = btn.dataset.placement;
        syncAllToggles();
        sendJson({ type: 'set_placement', placement: state.displayPlacement });
      });
    });
    $('capture-target-select').addEventListener('change', (e) => {
      sendJson({ type: 'set_capture_target', target: e.target.value });
    });
    $('btn-fit-mode').addEventListener('click', () => {
      state.fitMode = state.fitMode === 'cover' ? 'contain' : 'cover';
      savePrefs();
      syncAllToggles();
    });
    $('btn-flip-h').addEventListener('click', () => {
      state.flipH = !state.flipH;
      syncAllToggles();
      sendJson({ type: 'toggle_option', option: 'flip_h', enabled: state.flipH });
    });
    $('btn-flip-v').addEventListener('click', () => {
      state.flipV = !state.flipV;
      syncAllToggles();
      sendJson({ type: 'toggle_option', option: 'flip_v', enabled: state.flipV });
    });
    $('btn-reset-zoom').addEventListener('click', resetDisplayZoom);

    // Controls sheet
    document.querySelectorAll('[data-sys-action]').forEach((btn) => {
      btn.addEventListener('click', () => {
        sendJson({ type: 'system_action', action: btn.dataset.sysAction });
      });
    });
    $('btn-keep-awake').addEventListener('click', () => {
      state.keepAwakeEnabled = !state.keepAwakeEnabled;
      syncAllToggles();
      sendJson({ type: 'toggle_option', option: 'keep_awake', enabled: state.keepAwakeEnabled });
      showToast(state.keepAwakeEnabled ? 'Mac will stay awake' : 'Keep awake disabled');
    });

    // Apps & Shortcuts tabs
    document.querySelectorAll('[data-apps-tab]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const tab = btn.dataset.appsTab;
        document.querySelectorAll('[data-apps-tab]').forEach((b) => b.classList.toggle('is-active', b === btn));
        $('pane-running-apps').hidden = tab !== 'running';
        $('pane-shortcuts').hidden = tab !== 'shortcuts';
      });
    });
    $('volume-slider')?.addEventListener('input', (e) => {
      const val = Number(e.target.value) || 0;
      const lbl = $('volume-slider-val');
      if (lbl) lbl.textContent = `${val}%`;
      sendJsonRaw({ type: 'system_action', action: 'set_volume', value: val });
    });
    $('shortcut-form')?.addEventListener('submit', (e) => {
      e.preventDefault();
      const inp = $('shortcut-name-input');
      const name = inp?.value.trim();
      if (!name) return;
      sendJson({ type: 'run_shortcut', name });
      inp.value = '';
    });
    $('custom-macro-form').addEventListener('submit', (e) => {
      e.preventDefault();
      const label = $('custom-macro-label').value.trim();
      const raw = $('custom-macro-key').value.trim();
      if (!label || !raw) return;
      state.customMacros.push({ label, raw });
      localStorage.setItem(STORAGE_MACROS, JSON.stringify(state.customMacros));
      $('custom-macro-label').value = '';
      $('custom-macro-key').value = '';
      renderCustomMacros();
    });

    // Keyboard drawer: sticky modifiers (double-tap locks; single tap auto-releases after next key)
    document.querySelectorAll('.kb-mod').forEach((btn) => {
      btn.addEventListener('click', () => {
        const m = btn.dataset.mod;
        const now = performance.now();
        if (state.activeMods.has(m)) {
          if (!state.lockedMods.has(m) && (now - (state.lastModTap[m] || 0)) < 380) {
            state.lockedMods.add(m);
          } else {
            state.activeMods.delete(m);
            state.lockedMods.delete(m);
          }
        } else {
          state.activeMods.add(m);
          state.lastModTap[m] = now;
        }
        syncModifierUI();
      });
    });
    document.querySelectorAll('[data-key]').forEach((btn) => {
      btn.addEventListener('click', () => {
        sendJsonRaw({
          type: 'input',
          event: { kind: 'key_press', key: btn.dataset.key, modifiers: Array.from(state.activeMods) },
        });
        for (const m of Array.from(state.activeMods)) {
          if (!state.lockedMods.has(m)) state.activeMods.delete(m);
        }
        syncModifierUI();
      });
    });
    document.querySelectorAll('[data-combo]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const [modsStr, key] = btn.dataset.combo.split(':');
        const mods = modsStr ? modsStr.split(',') : [];
        sendJsonRaw({ type: 'input', event: { kind: 'key_press', key, modifiers: mods } });
      });
    });
    $('text-send-form').addEventListener('submit', (e) => {
      e.preventDefault();
      const input = $('type-input');
      if (!input.value) return;
      sendJsonRaw({ type: 'input', event: { kind: 'text', text: input.value } });
      input.value = '';
    });

    // Clipboard sheet
    $('toggle-clipboard-sync').addEventListener('change', (e) => {
      state.clipboardEnabled = e.target.checked;
      sendJson({ type: 'toggle_option', option: 'clipboard_sync', enabled: state.clipboardEnabled });
    });
    $('clipboard-box').addEventListener('input', () => {
      $('clipboard-char-count').textContent = `${$('clipboard-box').value.length} chars`;
    });
    $('btn-push-clipboard').addEventListener('click', () => {
      sendJson({ type: 'clipboard_push', text: $('clipboard-box').value || '' });
      $('clipboard-status').textContent = state.clipboardEnabled ? 'Sent to Mac clipboard.' : 'Turn on Clipboard Sync first.';
    });
    $('btn-pull-clipboard').addEventListener('click', () => sendJson({ type: 'clipboard_pull' }));
    $('btn-copy-local').addEventListener('click', () => {
      navigator.clipboard?.writeText($('clipboard-box').value || '')
        .then(() => showToast('Copied locally'))
        .catch(() => showToast('Copy unavailable over HTTP LAN'));
    });
    $('btn-push-clip-image').addEventListener('click', () => $('clip-image-picker').click());
    $('clip-image-picker').addEventListener('change', (e) => {
      const f = e.target.files && e.target.files[0];
      if (!f) return;
      const rd = new FileReader();
      rd.onload = () => {
        if (typeof rd.result === 'string') {
          sendJson({ type: 'clipboard_image_push', data_url: rd.result });
          const img = $('clip-image-preview');
          img.src = rd.result;
          img.hidden = false;
          $('btn-clear-clip-image').hidden = false;
        }
      };
      rd.readAsDataURL(f);
      e.target.value = '';
    });
    $('btn-clear-clip-image').addEventListener('click', () => {
      $('clip-image-preview').hidden = true;
      $('btn-clear-clip-image').hidden = true;
    });

    // Files sheet
    const dz = $('drop-zone');
    const picker = $('file-picker');
    $('btn-pick-file').addEventListener('click', () => picker.click());
    picker.addEventListener('change', () => {
      if (picker.files && picker.files[0]) uploadFile(picker.files[0]);
      picker.value = '';
    });
    ['dragenter', 'dragover'].forEach((ev) => dz.addEventListener(ev, (e) => { e.preventDefault(); dz.classList.add('is-drag'); }));
    ['dragleave', 'drop'].forEach((ev) => dz.addEventListener(ev, (e) => { e.preventDefault(); dz.classList.remove('is-drag'); }));
    dz.addEventListener('drop', (e) => {
      const f = e.dataTransfer?.files?.[0];
      if (f) uploadFile(f);
    });

    // Global keyboard shortcut: Escape closes sheets/menus/keyboard
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        if (state.activeSheet) closeAllSheets();
        else if (!$('more-menu').hidden) setMoreMenuOpen(false);
        else if (!$('kb-drawer').hidden) toggleKeyboard(false);
      }
    });

    document.addEventListener('visibilitychange', () => {
      if (!document.hidden && state.token) {
        if (!state.ws || state.ws.readyState === WebSocket.CLOSED) connectWebSocket();
        acquireWakeLock();
      }
    });

    if (window.visualViewport) {
      window.visualViewport.addEventListener('resize', syncVisualViewport);
      window.visualViewport.addEventListener('scroll', syncVisualViewport);
      syncVisualViewport();
    }

    $('btn-quick-zoom')?.addEventListener('click', () => {
      haptic(8);
      if (state.displayZoom > 1.08) {
        resetDisplayZoom();
      } else {
        state.displayZoom = 2.2;
        applyDisplayTransform();
      }
    });
    $('btn-dock-collapse')?.addEventListener('click', () => {
      setDockCollapsed(true);
      haptic(6);
    });
    $('btn-more-hide-dock')?.addEventListener('click', () => {
      setMoreMenuOpen(false);
      setDockCollapsed(true);
      haptic(6);
    });
    $('btn-more-disconnect')?.addEventListener('click', () => {
      setMoreMenuOpen(false);
      leaveWorkspace('Disconnected. Request access to reconnect.');
    });
    $('btn-dock-restore')?.addEventListener('click', () => {
      setDockCollapsed(false);
      haptic(6);
    });
    $('btn-more-split')?.addEventListener('click', () => {
      state.splitMode = !state.splitMode;
      savePrefs();
      syncSplitModeUI();
      syncModeUI(false);
      setMoreMenuOpen(false);
      haptic(10);
      showToast(state.splitMode ? 'Split Trackpad on (portrait)' : 'Split Trackpad off');
    });

    window.addEventListener('resize', () => { syncSplitModeUI(); if (state.token) sendClientViewport(); });
    window.addEventListener('orientationchange', () => { setTimeout(() => { syncSplitModeUI(); syncVisualViewport(); if (state.token) sendClientViewport(); }, 200); });
    window.addEventListener('pagehide', () => {
      stopScrollMomentum();
      if (state.videoDecoder) {
        try { state.videoDecoder.close(); } catch {}
        state.videoDecoder = null;
        state.h264Configured = false;
      }
      if (state.ws && state.ws.readyState === WebSocket.OPEN) {
        try { state.ws.close(1000, 'pagehide'); } catch {}
      }
    });

    if (window.isSecureContext && 'serviceWorker' in navigator) {
      navigator.serviceWorker.register('/sw.js').catch(() => {});
    }

    renderCustomMacros();
    setupLiveStageInput();
    setupSplitTrackpad();
    syncSplitModeUI();
  }

  // ==================== BOOT ====================
  wireControls();
  fetchHostInfo();
  if (state.token) {
    enterWorkspace();
  }
})();
