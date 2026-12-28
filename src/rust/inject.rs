/// Script injected at document start into every page webview.
/// It never touches page globals other than a single `window.__qz` namespace.
pub const PROBE_JS: &str = r##"
(() => {
  if (window.__qz) return;
  const q = window.__qz = { media: false, capture: false, dirty: false, _fq: '', _fi: -1, _ranges: [] };

  // Camera/microphone capture (video calls) is a GC root: a reload would drop
  // the device stream mid-meeting. Track live tracks opened through
  // getUserMedia; PERM_JS wraps this wrapper, so permission prompts still run.
  (() => {
    try {
      const md = navigator.mediaDevices;
      if (!md || !md.getUserMedia) return;
      const orig = md.getUserMedia.bind(md);
      let liveTracks = 0;
      md.getUserMedia = async (constraints) => {
        const stream = await orig(constraints);
        try {
          for (const t of stream.getTracks()) {
            liveTracks += 1;
            t.addEventListener('ended', () => {
              liveTracks = Math.max(0, liveTracks - 1);
              q.capture = liveTracks > 0;
            });
          }
          q.capture = liveTracks > 0;
        } catch (e) {}
        return stream;
      };
    } catch (e) {}
  })();

  const check = () => {
    try {
      let media = false;
      document.querySelectorAll('video,audio').forEach(m => {
        if (!m.paused && !m.ended && m.readyState > 1) media = true;
      });
      q.media = media;
      let dirty = false;
      document.querySelectorAll('input,textarea,[contenteditable=""],[contenteditable="true"]').forEach(el => {
        if (el.disabled || el.readOnly) return;
        const t = (el.type || '').toLowerCase();
        if (el.tagName === 'INPUT' && ['hidden','checkbox','radio','submit','button','file','range','color','image'].includes(t)) return;
        const v = el.isContentEditable ? el.innerText : el.value;
        if (v && String(v).trim().length > 0) dirty = true;
      });
      q.dirty = dirty;
    } catch (e) {}
  };
  q.probe = () => JSON.stringify({
    media: !!q.media, capture: !!q.capture, dirty: !!q.dirty,
    scrollY: Math.round(window.scrollY || 0),
    url: location.href, title: document.title
  });
  setInterval(check, 2000);
  ['input','change','play','pause','focusin'].forEach(ev => document.addEventListener(ev, check, true));

  const ensureStyle = () => {
    if (q._style) return;
    try {
      const s = document.createElement('style');
      s.textContent = '::highlight(qz-find){background-color:rgba(255,208,92,.55);color:inherit}::highlight(qz-find-cur){background-color:#f3b23c;color:#1b1b1b}';
      (document.head || document.documentElement).appendChild(s);
      q._style = s;
    } catch (e) {}
  };
  document.addEventListener('DOMContentLoaded', ensureStyle);

  q.clearFind = () => {
    q._fq = ''; q._fi = -1; q._ranges = [];
    try {
      if (window.CSS && CSS.highlights) {
        CSS.highlights.delete('qz-find');
        CSS.highlights.delete('qz-find-cur');
      }
    } catch (e) {}
  };

  q.find = (query, forward) => {
    try {
      ensureStyle();
      if (!query) { q.clearFind(); return JSON.stringify({ count: 0, index: -1 }); }
      if (q._fq !== query || !q._ranges.length) {
        q.clearFind();
        q._fq = query;
        const needle = query.toLowerCase();
        const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT, {
          acceptNode(n) {
            if (!n.nodeValue || !n.nodeValue.trim()) return NodeFilter.FILTER_REJECT;
            const p = n.parentElement;
            if (!p || /^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|OPTION)$/.test(p.tagName)) return NodeFilter.FILTER_REJECT;
            return NodeFilter.FILTER_ACCEPT;
          }
        });
        let n;
        while ((n = walker.nextNode())) {
          const text = n.nodeValue.toLowerCase();
          let i = 0;
          while ((i = text.indexOf(needle, i)) !== -1) {
            const r = document.createRange();
            r.setStart(n, i); r.setEnd(n, i + needle.length);
            q._ranges.push(r);
            i += Math.max(1, needle.length);
          }
        }
        if (window.CSS && CSS.highlights && window.Highlight && q._ranges.length) {
          CSS.highlights.set('qz-find', new Highlight(...q._ranges));
        }
      }
      const count = q._ranges.length;
      if (!count) return JSON.stringify({ count: 0, index: -1 });
      q._fi = (q._fi + (forward ? 1 : -1) + count) % count;
      const cur = q._ranges[q._fi];
      if (window.CSS && CSS.highlights && window.Highlight) {
        CSS.highlights.set('qz-find-cur', new Highlight(cur));
      }
      const el = cur.startContainer.parentElement;
      if (el && el.scrollIntoView) el.scrollIntoView({ block: 'center', behavior: 'smooth' });
      return JSON.stringify({ count, index: q._fi });
    } catch (e) {
      return JSON.stringify({ count: 0, index: -1, error: String(e) });
    }
  };
})();
"##;


/// Default site permission policy, installed before page scripts run:
/// - Notifications are always denied.
/// - Camera / microphone / geolocation ask the shell first; only after the
///   user approves does the wrapped call reach WebKit (or, for geolocation on
///   macOS, the shell's CoreLocation helper via `pinea-bridge://geo`).
pub const PERM_JS: &str = r##"
(() => {
  if (window.__qzPerm) return;
  window.__qzPerm = true;

  // Bridge transport: `window.open` becomes a new-window request that the
  // shell intercepts and denies (no effect on the document). A cancelled
  // top-level navigation still fires `beforeunload` and drops keyboard focus
  // in WebView2. WebKitGTK (Linux) blocks programmatic window.open, so it
  // keeps the navigation path.
  const nativeOpen = typeof window.open === 'function' ? window.open.bind(window) : null;
  const useNavTransport = !nativeOpen || /Linux/.test(navigator.userAgent || '');
  const openBridge = (url) => {
    if (useNavTransport) window.location.href = url;
    else nativeOpen(url, '_blank');
  };

  const pending = new Map();
  let seq = 0;
  // Subframes are never prompted: a cross-origin iframe must not inherit the
  // top-level document's camera/microphone/geolocation grant.
  let isTop = false;
  try { isTop = window.top === window; } catch (e) {}

  window.__qzPermAnswer = (id, allow) => {
    const entry = pending.get(id);
    if (!entry) return;
    pending.delete(id);
    clearTimeout(entry.timer);
    entry.resolve(!!allow);
  };

  const ask = (kind) => new Promise((resolve) => {
    if (!isTop) {
      resolve(false);
      return;
    }
    let origin = '';
    try { origin = location.origin; } catch (e) {}
    if (!origin || origin === 'null' || !/^https?:$/.test(location.protocol)) {
      resolve(false);
      return;
    }
    const id = 'p' + (++seq) + '_' + Date.now();
    const timer = setTimeout(() => {
      if (pending.delete(id)) resolve(false);
    }, 45000);
    pending.set(id, { resolve, timer });
    try {
      openBridge('pinea-bridge://perm?d=' + encodeURIComponent(JSON.stringify({ id, kind, origin })));
    } catch (e) {
      pending.delete(id);
      clearTimeout(timer);
      resolve(false);
    }
  });

  // --- Notifications: always denied ---
  try {
    const deniedNotification = function Notification() {
      throw new TypeError('Notifications are blocked');
    };
    deniedNotification.permission = 'denied';
    deniedNotification.maxActions = 0;
    deniedNotification.requestPermission = function (cb) {
      if (typeof cb === 'function') { try { setTimeout(() => cb('denied'), 0); } catch (e) {} }
      return Promise.resolve('denied');
    };
    Object.defineProperty(window, 'Notification', {
      value: deniedNotification, configurable: true, writable: true
    });
  } catch (e) {
    try { window.Notification = undefined; } catch (e2) {}
  }

  // --- Camera / microphone: ask before calling WebKit ---
  // Patch the prototype, not the instance: WebKit may hand out a fresh
  // wrapper for `navigator.mediaDevices` once the one seen at document start
  // is garbage collected, which would silently drop an instance-level patch.
  try {
    const md = navigator.mediaDevices;
    if (md && typeof md.getUserMedia === 'function') {
      const proto = Object.getPrototypeOf(md) || md;
      const nativeGetUserMedia = md.getUserMedia.bind(md);
      const wrappedGetUserMedia = async function (constraints) {
        const c = constraints || {};
        let allowed = true;
        if (c.video) allowed = await ask('camera');
        if (allowed && c.audio) allowed = await ask('microphone');
        if (!allowed) throw new DOMException('Permission denied', 'NotAllowedError');
        return nativeGetUserMedia(constraints);
      };
      try {
        Object.defineProperty(proto, 'getUserMedia', {
          value: wrappedGetUserMedia, configurable: true, writable: true
        });
      } catch (e) {
        proto.getUserMedia = wrappedGetUserMedia;
      }
    }
  } catch (e) {}

  // --- Geolocation: ask first; on macOS resolve through the shell helper ---
  try {
    const geo = navigator.geolocation;
    const isMac = /Macintosh/i.test(navigator.userAgent || '');
    if (geo) {
      let geoSeq = 0;
      const geoPending = new Map();
      const geoError = (code, message) => ({
        code, message,
        PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3
      });
      window.__qzGeoResult = (id, res) => {
        const entry = geoPending.get(id);
        if (!entry) return;
        geoPending.delete(id);
        clearTimeout(entry.timer);
        if (entry.cancelled) return;
        if (res && res.ok) {
          const position = {
            coords: {
              latitude: res.lat, longitude: res.lon, accuracy: res.acc || 0,
              altitude: null, altitudeAccuracy: null, heading: null, speed: null
            },
            timestamp: res.ts || Date.now()
          };
          try { if (typeof entry.success === 'function') entry.success(position); } catch (e) {}
        } else {
          try {
            if (typeof entry.error === 'function') {
              entry.error(geoError((res && res.code) || 2, (res && res.message) || 'Position unavailable'));
            }
          } catch (e) {}
        }
      };
      const locateViaShell = (success, error) => {
        let origin = '';
        try { origin = location.origin; } catch (e) {}
        if (!origin || origin === 'null' || !/^https?:$/.test(location.protocol)) {
          if (typeof error === 'function') { try { error(geoError(1, 'User denied Geolocation')); } catch (e) {} }
          return;
        }
        const id = 'g' + (++geoSeq) + '_' + Date.now();
        const timer = setTimeout(() => {
          if (!geoPending.delete(id)) return;
          if (typeof error === 'function') { try { error(geoError(3, 'Timeout expired')); } catch (e) {} }
        }, 15000);
        geoPending.set(id, { success, error, timer, cancelled: false });
        try {
          openBridge('pinea-bridge://geo?d=' + encodeURIComponent(JSON.stringify({ id, origin })));
        } catch (e) {
          geoPending.delete(id);
          clearTimeout(timer);
          if (typeof error === 'function') { try { error(geoError(2, 'Position unavailable')); } catch (e2) {} }
        }
      };
      const nativeGet = geo.getCurrentPosition ? geo.getCurrentPosition.bind(geo) : null;
      const nativeWatch = geo.watchPosition ? geo.watchPosition.bind(geo) : null;
      const nativeClear = geo.clearWatch ? geo.clearWatch.bind(geo) : null;
      const getPos = function (success, error, options) {
        ask('geolocation').then((allow) => {
          if (!allow) {
            if (typeof error === 'function') { try { error(geoError(1, 'User denied Geolocation')); } catch (e) {} }
            return;
          }
          if (isMac) {
            locateViaShell(success, error);
          } else if (nativeGet) {
            nativeGet(success, error, options);
          } else if (typeof error === 'function') {
            try { error(geoError(2, 'Position unavailable')); } catch (e) {}
          }
        });
      };
      const watches = new Map();
      let watchSeq = 0;
      const watchPos = function (success, error, options) {
        const fake = ++watchSeq;
        const state = { cancelled: false, real: null };
        watches.set(fake, state);
        if (isMac) {
          getPos(
            (p) => { if (!state.cancelled && typeof success === 'function') { try { success(p); } catch (e) {} } },
            (err) => { if (!state.cancelled && typeof error === 'function') { try { error(err); } catch (e) {} } },
            options
          );
        } else {
          ask('geolocation').then((allow) => {
            if (state.cancelled) return;
            if (!allow) {
              if (typeof error === 'function') { try { error(geoError(1, 'User denied Geolocation')); } catch (e) {} }
              return;
            }
            if (nativeWatch) state.real = nativeWatch(success, error, options);
          });
        }
        return fake;
      };
      const clearWatch = function (id) {
        const state = watches.get(id);
        if (!state) return;
        state.cancelled = true;
        watches.delete(id);
        if (state.real != null && nativeClear) { try { nativeClear(state.real); } catch (e) {} }
      };
      const def = (obj, name, fn) => {
        try { Object.defineProperty(obj, name, { value: fn, configurable: true, writable: true }); }
        catch (e) { try { obj[name] = fn; } catch (e2) {} }
      };
      // Same wrapper-lifetime caveat as getUserMedia: patch the prototype so
      // fresh Geolocation wrappers keep the permission gate.
      const geoProto = Object.getPrototypeOf(geo) || geo;
      def(geoProto, 'getCurrentPosition', getPos);
      def(geoProto, 'watchPosition', watchPos);
      def(geoProto, 'clearWatch', clearWatch);
    }
  } catch (e) {}
})();
"##;

/// Page -> shell bridge. Signals are encoded as `pinea-bridge://` URLs and
/// sent with `window.open(..., '_blank')`: the shell's new-window handler
/// routes and denies them, so remote pages need no shell IPC access, page CSP
/// cannot block them (unlike an iframe's frame-src), and the document is not
/// disturbed (unlike a cancelled top-level navigation).
pub const BRIDGE_JS: &str = r##"
(() => {
  if (window.__qzBridge) return;
  window.__qzBridge = true;
  const nativeOpen = typeof window.open === 'function' ? window.open.bind(window) : null;
  const useNavTransport = !nativeOpen || /Linux/.test(navigator.userAgent || '');
  const send = (kind, data) => {
    try {
      const url = 'pinea-bridge://' + kind + '?d=' + encodeURIComponent(JSON.stringify(data || {}));
      // A cancelled top-level navigation still fires `beforeunload` and drops
      // input focus in WebView2; new-window requests handled by the shell do
      // not. WebKitGTK (Linux) blocks programmatic window.open, so it keeps the
      // navigation path.
      if (useNavTransport) window.location.href = url;
      else nativeOpen(url, '_blank');
    } catch (e) {}
  };
  document.addEventListener('contextmenu', (e) => {
    try {
      const t = e.target;
      const closest = (sel) => (t && t.closest ? t.closest(sel) : null);
      if (closest('input, textarea, select, [contenteditable=""], [contenteditable="true"]')) return;
      e.preventDefault();
      const a = closest('a[href]');
      const img = closest('img');
      let link = a ? (a.href || '') : '';
      if (link.length > 2048) link = '';
      let imgSrc = '';
      if (img) {
        const s = img.currentSrc || img.src || '';
        if (s && !s.startsWith('data:') && s.length < 2048) imgSrc = s;
      }
      const sel = window.getSelection ? String(window.getSelection()) : '';
      send('ctx', { link, img: imgSrc, sel: sel.length > 0 });
    } catch (err) {
      send('ctx', { link: '', img: '', sel: false });
    }
  }, true);
})();
"##;

/// Page-side keyboard shortcut forwarder for Windows / Linux.
///
/// macOS intercepts keys in the native NSEvent monitor before any webview sees
/// them; on Windows the WebView2 input pipeline never lets menu accelerators
/// fire, so page webviews match the shared table (same file the shell UI loads)
/// in the capture phase and forward the action id to Rust over the bridge.
#[cfg(not(target_os = "macos"))]
pub const KEYS_JS: &str = concat!(
    include_str!("../ui/shortcuts.js"),
    r#"
(() => {
  if (window.__qzKeys) return;
  window.__qzKeys = true;
  // Bridge transport: see BRIDGE_JS (new-window request denied by the shell;
  // Linux WebKitGTK keeps the navigation path because it blocks programmatic
  // window.open).
  const nativeOpen = typeof window.open === 'function' ? window.open.bind(window) : null;
  const useNavTransport = !nativeOpen || /Linux/.test(navigator.userAgent || '');
  window.addEventListener('keydown', (e) => {
    try {
      if (!e.isTrusted) return;
      const act = window.__qzShortcutAction && window.__qzShortcutAction(e);
      if (!act) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (act === 'close_tab' && e.repeat) return;
      const url = 'pinea-bridge://key?d=' + encodeURIComponent(JSON.stringify({ id: act, t: '__PINEA_KEY_TOKEN__' }));
      if (useNavTransport) window.location.href = url;
      else nativeOpen(url, '_blank');
    } catch (err) {}
  }, true);
})();
"#
);

/// Popup `window.close()` shim, injected into Pinea-owned popup webviews
/// (sized `window.open` / OAuth popups). wry binds WebView2's
/// WindowCloseRequested to `DestroyWindow(container)`, which would leave
/// the popup window empty instead of closing it, so `window.close()` is
/// routed to the shell as a bridge navigation that tears down the popup
/// webview and its window. Same token-in-closure pattern as `CLOSE_SHIM_JS`.
pub const POPUP_CLOSE_JS: &str = r##"
(() => {
  try { if (window.top !== window) return; } catch (e) { return; }
  if (window.__qzPopupClose) return;
  window.__qzPopupClose = true;
  const token = '__PINEA_CLOSE_TOKEN__';
  const nativeOpen = typeof window.open === 'function' ? window.open.bind(window) : null;
  const useNavTransport = !nativeOpen || /Linux/.test(navigator.userAgent || '');
  window.close = function close() {
    try {
      const url = 'pinea-bridge://popup-close?d=' + encodeURIComponent(JSON.stringify({ t: token }));
      if (useNavTransport) window.location.href = url;
      else nativeOpen(url, '_blank');
    } catch (e) {}
  };
})();
"##;

/// Popup `window.close()` shim, injected only into script-opened tabs
/// (`window.open` / target=_blank). wry binds WebView2's WindowCloseRequested
/// to `DestroyWindow(hwnd)`, which would destroy the shell rather than close
/// the tab, so `window.close` is routed to the shell as a bridge navigation.
/// The per-webview token lives in this IIFE closure and never shows up in
/// `window.close.toString()`; frames never get the shim (top-frame only).
pub const CLOSE_SHIM_JS: &str = r##"
(() => {
  try { if (window.top !== window) return; } catch (e) { return; }
  if (window.__qzClose) return;
  window.__qzClose = true;
  const token = '__PINEA_CLOSE_TOKEN__';
  const nativeOpen = typeof window.open === 'function' ? window.open.bind(window) : null;
  const useNavTransport = !nativeOpen || /Linux/.test(navigator.userAgent || '');
  window.close = function close() {
    try {
      const url = 'pinea-bridge://close?d=' + encodeURIComponent(JSON.stringify({ t: token }));
      if (useNavTransport) window.location.href = url;
      else nativeOpen(url, '_blank');
    } catch (e) {}
  };
})();
"##;
