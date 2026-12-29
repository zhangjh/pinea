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

/// Page-side helpers for Page Copilot（P1-3）：按段落提取带编号 [pN] 的页面正文、
/// 表格提取、引用定位高亮、划词快捷动作气泡。只挂在 `window.__qz` 既有命名空间上；
/// 划词桥 token 通过占位符 `__PINEA_AI_TOKEN__` 在注入时替换为每 webview 随机值。
pub const PAGE_AI_JS: &str = r##"
(() => {
  try { if (window.top !== window) return; } catch (e) { return; }
  if (window.__qzAi) return;
  window.__qzAi = true;
  const q = window.__qz || (window.__qz = {});
  if (q.aiExtract) return;
  const TOKEN = '__PINEA_AI_TOKEN__';
  const clean = (s) => String(s == null ? '' : s).replace(/\s+/g, ' ').trim();
  const SKIP_SEL = 'script,style,noscript,template,svg,canvas,iframe,object,embed,video,audio,nav,footer,aside,select,textarea,button,[aria-hidden="true"],[role="navigation"],[role="complementary"],[role="banner"]';
  const BLOCK_SEL = 'h1,h2,h3,h4,h5,h6,p,li,blockquote,pre,figcaption,dt,dd';
  const MAX_BLOCKS = 600;
  const MAX_JS_CHARS = 160000;
  const SEL_MAX = 6000;

  const visible = (el) => {
    try {
      if (!el || !el.getClientRects || !el.getClientRects().length) return false;
      const cs = getComputedStyle(el);
      return cs.display !== 'none' && cs.visibility !== 'hidden' && cs.opacity !== '0';
    } catch (e) { return false; }
  };

  const tableRows = (t, maxRows, maxCols) => {
    const rows = [];
    const trs = t.rows || [];
    let clipped = trs.length > maxRows;
    for (let i = 0; i < trs.length && i < maxRows; i++) {
      const cells = trs[i].cells || [];
      if (cells.length > maxCols) clipped = true;
      const row = [];
      for (let j = 0; j < cells.length && j < maxCols; j++) {
        row.push(clean(cells[j].innerText || cells[j].textContent));
      }
      if (row.some((c) => c)) rows.push(row);
    }
    return { rows, truncated: clipped };
  };

  const tableText = (rows) => {
    let s = rows.slice(0, 40).map((r) => r.join(' | ')).join('\n');
    if (s.length > 2400) s = s.slice(0, 2400) + '…';
    return s;
  };

  q._aiEls = [];
  q.aiExtract = () => {
    try {
      const els = [];
      const blocks = [];
      let total = 0;
      let truncated = false;
      const push = (el, kind, text) => {
        if (!text || text.length < 2) return true;
        if (blocks.length >= MAX_BLOCKS || total >= MAX_JS_CHARS) { truncated = true; return false; }
        els.push(el);
        const id = 'p' + els.length;
        blocks.push({ id, kind, text });
        total += text.length;
        return true;
      };
      let root = document.body || document.documentElement;
      let best = null;
      let bestLen = 0;
      document.querySelectorAll('main, article, [role="main"]').forEach((el) => {
        if (!visible(el)) return;
        const len = (el.innerText || '').length;
        if (len > bestLen) { bestLen = len; best = el; }
      });
      if (best && bestLen >= 300) root = best;
      if (root) {
        const tableSpecs = new Map();
        root.querySelectorAll('table').forEach((t) => {
          if (!visible(t)) return;
          if (t.closest && t.closest(SKIP_SEL)) return;
          let nested = false;
          for (let p = t.parentElement; p; p = p.parentElement) {
            if (tableSpecs.has(p)) { nested = true; break; }
          }
          if (nested) return;
          const got = tableRows(t, 200, 40);
          if (!got.rows.length) return;
          if (got.rows.length < 2 && got.rows[0].length < 2) return;
          const cap = clean((t.caption && t.caption.innerText) || t.getAttribute('aria-label') || '');
          tableSpecs.set(t, (cap ? cap + '：\n' : '') + tableText(got.rows));
        });
        const candidates = Array.from(root.querySelectorAll('table, ' + BLOCK_SEL));
        for (const el of candidates) {
          if (el.tagName === 'TABLE') {
            const spec = tableSpecs.get(el);
            if (!spec) continue;
            if (!push(el, 'table', spec)) break;
            continue;
          }
          if (!visible(el)) continue;
          if (el.closest && el.closest(SKIP_SEL)) continue;
          if (el.querySelector && el.querySelector('table, ' + BLOCK_SEL)) continue;
          const tag = el.tagName.toLowerCase();
          let text;
          if (tag === 'pre') {
            text = String(el.innerText || el.textContent || '').replace(/[ \t]+/g, ' ').replace(/\n{3,}/g, '\n\n').trim();
          } else {
            text = clean(el.innerText || el.textContent);
          }
          if (!push(el, tag, text)) break;
        }
      }
      q._aiEls = els;
      let selection = '';
      try { selection = clean(window.getSelection ? String(window.getSelection()) : '').slice(0, SEL_MAX); } catch (e) {}
      return JSON.stringify({
        title: document.title || '',
        url: location.href || '',
        lang: document.documentElement ? (document.documentElement.lang || '') : '',
        blocks, selection, truncated
      });
    } catch (e) {
      return JSON.stringify({ error: String(e && e.message ? e.message : e) });
    }
  };

  q.aiTables = () => {
    try {
      const out = [];
      const seen = new Set();
      const tables = document.querySelectorAll('table');
      let ti = 0;
      for (const t of tables) {
        if (out.length >= 12) break;
        let nested = false;
        for (let p = t.parentElement; p; p = p.parentElement) {
          if (seen.has(p)) { nested = true; break; }
        }
        if (nested) continue;
        if (!visible(t)) continue;
        if (t.closest && t.closest(SKIP_SEL)) continue;
        const got = tableRows(t, 300, 40);
        if (!got.rows.length) continue;
        if (got.rows.length < 2 && got.rows[0].length < 2) continue;
        seen.add(t);
        ti += 1;
        const caption = clean((t.caption && t.caption.innerText) || t.getAttribute('aria-label') || '');
        out.push({ id: 't' + ti, caption, rows: got.rows, truncated: got.truncated });
      }
      return JSON.stringify({ tables: out });
    } catch (e) {
      return JSON.stringify({ error: String(e && e.message ? e.message : e) });
    }
  };

  q.aiReveal = (id) => {
    try {
      const m = /^p(\d+)$/.exec(String(id || ''));
      const el = m ? (q._aiEls || [])[parseInt(m[1], 10) - 1] : null;
      if (!el || !el.isConnected) return JSON.stringify({ ok: false });
      try { el.scrollIntoView({ block: 'center', inline: 'nearest' }); } catch (e) { try { el.scrollIntoView(); } catch (e2) {} }
      const r = el.getBoundingClientRect();
      const d = document.createElement('div');
      d.style.cssText = 'position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #f3b23c;background:rgba(243,178,60,.16);border-radius:4px;box-shadow:0 0 0 4px rgba(243,178,60,.18);';
      d.style.left = Math.max(0, r.left - 4) + 'px';
      d.style.top = Math.max(0, r.top - 4) + 'px';
      d.style.width = Math.max(8, r.width + 8) + 'px';
      d.style.height = Math.max(8, Math.min(r.height + 8, window.innerHeight)) + 'px';
      (document.documentElement || document.body).appendChild(d);
      setTimeout(() => { try { d.remove(); } catch (e) {} }, 1600);
      return JSON.stringify({ ok: true });
    } catch (e) {
      return JSON.stringify({ ok: false, error: String(e && e.message ? e.message : e) });
    }
  };

  // ---- 划词快捷动作：Shadow DOM 气泡，不污染页面样式 ----
  const nativeOpen = typeof window.open === 'function' ? window.open.bind(window) : null;
  const useNavTransport = !nativeOpen || /Linux/.test(navigator.userAgent || '');
  const bridgeOpen = (url) => {
    try {
      if (useNavTransport) window.location.href = url;
      else nativeOpen(url, '_blank');
    } catch (e) {}
  };
  let selHost = null;
  let selShown = '';
  let selTimer = null;
  let selDrag = false;
  const hideSel = () => {
    selShown = '';
    if (selHost) {
      try { selHost.remove(); } catch (e) {}
      selHost = null;
    }
  };
  const isOurs = (t) => !!(t && t.closest && t.closest('[data-qz-ai-sel]'));
  // 全部用 createElement/textContent 构建：Google 系页面启用 Trusted Types
  // （require-trusted-types-for 'script'），innerHTML 会直接抛 TypeError。
  const showSel = (rect, text) => {
    hideSel();
    try {
      const host = document.createElement('div');
      host.setAttribute('data-qz-ai-sel', '');
      const setP = (k, v) => host.style.setProperty(k, v, 'important');
      setP('all', 'initial');
      setP('position', 'fixed');
      setP('left', '0px');
      setP('top', '0px');
      setP('z-index', '2147483646');
      const sh = host.attachShadow ? host.attachShadow({ mode: 'open' }) : null;
      if (!sh) return;
      const bar = document.createElement('div');
      bar.style.cssText = 'display:flex;align-items:center;gap:1px;background:#1f2a24;color:#fff;border-radius:10px;padding:3px;box-shadow:0 6px 20px rgba(0,0,0,.26);font:12px/1.2 -apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC",sans-serif;white-space:nowrap;';
      const mk = (label, act) => {
        const b = document.createElement('button');
        b.type = 'button';
        b.setAttribute('data-a', act);
        b.textContent = label;
        b.style.cssText = 'appearance:none;border:0;background:transparent;color:#fff;font:inherit;padding:5px 8px;border-radius:7px;cursor:pointer;';
        b.addEventListener('mouseenter', () => { b.style.background = 'rgba(255,255,255,.16)'; });
        b.addEventListener('mouseleave', () => { b.style.background = 'transparent'; });
        return b;
      };
      bar.appendChild(mk('解释', 'explain'));
      bar.appendChild(mk('翻译', 'translate'));
      bar.appendChild(mk('总结', 'summarize'));
      bar.appendChild(mk('提取', 'extract'));
      sh.appendChild(bar);
      sh.addEventListener('mousedown', (e) => { e.preventDefault(); e.stopPropagation(); }, true);
      sh.addEventListener('click', (e) => {
        const b = e.target && e.target.closest ? e.target.closest('button[data-a]') : null;
        if (!b) return;
        e.preventDefault();
        e.stopPropagation();
        hideSel();
        bridgeOpen('pinea-bridge://ai?d=' + encodeURIComponent(JSON.stringify({ action: b.getAttribute('data-a'), text, t: TOKEN })));
        try { const s = window.getSelection(); if (s && s.removeAllRanges) s.removeAllRanges(); } catch (err) {}
      }, true);
      (document.documentElement || document.body).appendChild(host);
      const bw = bar.getBoundingClientRect().width || 200;
      const bh = bar.getBoundingClientRect().height || 30;
      let left = rect.left + rect.width / 2 - bw / 2;
      left = Math.max(6, Math.min(left, (window.innerWidth || 800) - bw - 6));
      let top = rect.top - bh - 8;
      if (top < 6) top = rect.bottom + 8;
      top = Math.max(6, Math.min(top, (window.innerHeight || 600) - bh - 6));
      setP('left', Math.round(left) + 'px');
      setP('top', Math.round(top) + 'px');
      selHost = host;
      selShown = text;
    } catch (e) {}
  };
  // 表单控件内的选区不走 window.getSelection：改为读 focused 控件的 selectionStart/End。
  const formSelInfo = () => {
    const ae = document.activeElement;
    if (!ae) return null;
    const tag = String(ae.tagName || '').toUpperCase();
    if (tag !== 'TEXTAREA' && tag !== 'INPUT') return null;
    if (tag === 'INPUT' && !/^(text|search|url|email|tel)$/i.test(String(ae.type || 'text'))) return null;
    let start = -1;
    let end = -1;
    try { start = ae.selectionStart; end = ae.selectionEnd; } catch (e) {}
    if (typeof start !== 'number' || typeof end !== 'number' || end <= start) return null;
    const text = String(ae.value || '').slice(start, end).trim();
    if (!text) return null;
    const r = ae.getBoundingClientRect();
    if (!r || (!r.width && !r.height)) return null;
    return { text: text.slice(0, SEL_MAX), rect: r };
  };
  const selInfo = () => {
    const form = formSelInfo();
    if (form) return form;
    const sel = window.getSelection ? window.getSelection() : null;
    if (!sel || sel.isCollapsed || !sel.rangeCount) return null;
    const text = String(sel).trim();
    if (!text) return null;
    const node = sel.anchorNode;
    const el = node && (node.nodeType === 1 ? node : node.parentElement);
    if (el && el.closest && el.closest('input,textarea,select')) return null;
    const r = sel.getRangeAt(0).getBoundingClientRect();
    if (!r || (!r.width && !r.height)) return null;
    return { text: text.slice(0, SEL_MAX), rect: r };
  };
  const applySel = () => {
    const info = selInfo();
    if (!info) {
      hideSel();
      return;
    }
    if (selHost && selShown === info.text) return;
    showSel(info.rect, info.text);
  };
  const queueSel = (e) => {
    if (e && isOurs(e.target)) return;
    clearTimeout(selTimer);
    selTimer = setTimeout(applySel, 10);
  };
  document.addEventListener('mousedown', (e) => {
    if (isOurs(e.target)) return;
    selDrag = true;
    hideSel();
  }, true);
  document.addEventListener('mouseup', (e) => {
    if (isOurs(e.target)) return;
    selDrag = false;
    queueSel(e);
  }, true);
  document.addEventListener('keyup', (e) => {
    if (e.shiftKey || e.key === 'Shift') queueSel(e);
  }, true);
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') hideSel(); }, true);
  document.addEventListener('selectionchange', () => {
    if (selDrag) return;
    clearTimeout(selTimer);
    selTimer = setTimeout(applySel, 120);
  });
  window.addEventListener('scroll', hideSel, true);
  window.addEventListener('resize', hideSel, true);

  // ---- 任务代理（P1-2）：结构化快照 + 动作集 ----
  // 只暴露四个动作（click/type/scroll/extract），导航与脚本执行不在工具集内；
  // 元素引用 `eN` 只在同一次快照内有效，页面变化后旧引用会失效。
  const AGENT_SEL = 'a[href],button,input,textarea,select,summary,[role="button"],[role="link"],[role="checkbox"],[role="radio"],[role="tab"],[role="switch"],[contenteditable=""],[contenteditable="true"]';
  const AGENT_MAX = 160;
  q._agentEls = [];
  const agentRole = (el) => {
    const tag = String(el.tagName || '').toLowerCase();
    const kind = String(el.type || '').toLowerCase();
    let role = '';
    try { role = String((el.getAttribute && el.getAttribute('role')) || '').toLowerCase(); } catch (e) {}
    if (role) return role;
    if (tag === 'a') return 'link';
    if (tag === 'button' || tag === 'summary') return 'button';
    if (tag === 'textarea') return 'textbox';
    if (tag === 'select') return 'select';
    if (tag === 'input') {
      if (kind === 'submit' || kind === 'button' || kind === 'image' || kind === 'reset') return 'button';
      if (kind === 'checkbox' || kind === 'radio') return kind;
      if (kind === 'search') return 'searchbox';
      return 'textbox';
    }
    if (el.isContentEditable) return 'textbox';
    return 'generic';
  };
  const agentName = (el) => {
    let aria = '';
    let ph = '';
    let alt = '';
    try {
      if (el.getAttribute) {
        aria = String(el.getAttribute('aria-label') || el.getAttribute('title') || '');
        ph = String(el.getAttribute('placeholder') || '');
        alt = String(el.getAttribute('alt') || '');
      }
    } catch (e) {}
    const txt = clean(el.innerText || el.textContent || '');
    const kind = String(el.type || '').toLowerCase();
    const val = (el.tagName === 'INPUT' && (kind === 'submit' || kind === 'button')) ? String(el.value || '') : '';
    return (aria || txt || val || ph || alt || '').slice(0, 120);
  };
  q.agentSnapshot = () => {
    try {
      const out = [];
      const els = [];
      const vh = window.innerHeight || 0;
      const all = document.querySelectorAll(AGENT_SEL);
      let truncated = false;
      for (const el of all) {
        if (out.length >= AGENT_MAX) { truncated = true; break; }
        try {
          if (!el.getClientRects || !el.getClientRects().length) continue;
          const cs = getComputedStyle(el);
          if (cs.display === 'none' || cs.visibility === 'hidden') continue;
          if (el.closest && el.closest('[aria-hidden="true"]')) continue;
          const r = el.getBoundingClientRect();
          const kind = String(el.type || '').toLowerCase();
          const role = agentRole(el);
          const item = {
            ref: 'e' + (els.length + 1),
            role,
            name: agentName(el),
            tag: String(el.tagName || '').toLowerCase(),
            type: kind,
            value: '',
            href: '',
            checked: el.checked === true,
            disabled: !!el.disabled || (el.getAttribute && el.getAttribute('aria-disabled') === 'true'),
            offscreen: !(r.bottom > -240 && r.top < vh + 480)
          };
          if (kind === 'password') item.value = '••••••';
          else if (el.tagName === 'SELECT' || role === 'textbox' || el.tagName === 'TEXTAREA') {
            item.value = String(el.value || '').slice(0, 120);
          }
          if (el.tagName === 'A' && el.href) item.href = String(el.href).slice(0, 300);
          els.push(el);
          out.push(item);
        } catch (e) {}
      }
      q._agentEls = els;
      let scrollH = vh;
      try {
        const de = document.documentElement;
        const bd = document.body;
        scrollH = Math.max(de ? de.scrollHeight : 0, bd ? bd.scrollHeight : 0, vh);
      } catch (e) {}
      return JSON.stringify({
        url: location.href || '',
        title: document.title || '',
        scrollY: Math.round(window.scrollY || 0),
        scrollH: Math.round(scrollH),
        viewportH: Math.round(vh),
        elements: out,
        truncated
      });
    } catch (e) {
      return JSON.stringify({ error: String(e && e.message ? e.message : e) });
    }
  };
  const agentEl = (ref) => {
    const m = /^e(\d{1,4})$/.exec(String(ref || ''));
    const el = m ? (q._agentEls || [])[parseInt(m[1], 10) - 1] : null;
    return el && el.isConnected ? el : null;
  };
  const agentSetValue = (el, value) => {
    try {
      const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      const desc = Object.getOwnPropertyDescriptor(proto, 'value');
      if (desc && desc.set) desc.set.call(el, value);
      else el.value = value;
    } catch (e) {
      try { el.value = value; } catch (e2) {}
    }
  };
  const agentScrollTo = (el) => {
    try { el.scrollIntoView({ block: 'center', inline: 'nearest' }); } catch (e) { try { el.scrollIntoView(); } catch (e2) {} }
  };
  const agentText = (s) => String(s == null ? '' : s)
    .replace(/\r/g, '')
    .replace(/[ \t\u00a0]+/g, ' ')
    .replace(/\n[ \t]+/g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
  const agentScrollable = (node) => {
    if (!node || node.nodeType !== 1) return null;
    let cs;
    try { cs = getComputedStyle(node); } catch (e) { return null; }
    if (!/auto|scroll|overlay/.test(String(cs.overflowY || ''))) return null;
    if (node.scrollHeight <= node.clientHeight + 4) return null;
    const r = node.getBoundingClientRect();
    if (r.width < 40 || r.height < 40) return null;
    return node;
  };
  // 整页滚不动时找内部可滚动容器：优先视口中心元素的可滚动祖先，其次面积最大者。
  const agentScroller = () => {
    let node = null;
    try {
      node = document.elementFromPoint((window.innerWidth || 0) / 2, (window.innerHeight || 0) / 2);
    } catch (e) {}
    while (node && node !== document.body && node !== document.documentElement) {
      const hit = agentScrollable(node);
      if (hit) return hit;
      node = node.parentElement;
    }
    let best = null;
    let bestArea = 0;
    let all = [];
    try { all = document.querySelectorAll('div,main,section,form,article,aside,ul,ol'); } catch (e) {}
    for (const cand of all) {
      const hit = agentScrollable(cand);
      if (!hit) continue;
      const r = hit.getBoundingClientRect();
      const area = r.width * r.height;
      if (area > bestArea) {
        bestArea = area;
        best = hit;
      }
    }
    return best;
  };
  q.agentAct = (cmd) => {
    try {
      const action = String((cmd && cmd.action) || '');
      const ref = String((cmd && cmd.ref) || '');
      const el = agentEl(ref);
      const needEl = () => {
        if (!el) throw new Error('元素不存在或页面已变化，请重新快照');
        if (el.disabled) throw new Error('元素被禁用');
        return el;
      };
      if (action === 'click') {
        const target = needEl();
        agentScrollTo(target);
        try { target.focus({ preventScroll: true }); } catch (e) {}
        target.click();
        return JSON.stringify({ ok: true, detail: 'clicked' });
      }
      if (action === 'type') {
        const target = needEl();
        const text = String((cmd && cmd.text) || '').slice(0, 2000);
        agentScrollTo(target);
        try { target.focus({ preventScroll: true }); } catch (e) {}
        if (target.isContentEditable) {
          target.textContent = text;
        } else if (target.tagName === 'SELECT') {
          target.value = text;
        } else {
          agentSetValue(target, text);
        }
        try { target.dispatchEvent(new Event('input', { bubbles: true })); } catch (e) {}
        try { target.dispatchEvent(new Event('change', { bubbles: true })); } catch (e) {}
        if (cmd && cmd.enter) {
          try {
            const kd = new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, bubbles: true });
            target.dispatchEvent(kd);
          } catch (e) {}
        }
        return JSON.stringify({ ok: true, detail: 'typed' });
      }
      if (action === 'scroll') {
        if (el) {
          agentScrollTo(el);
          return JSON.stringify({ ok: true, moved: 1, detail: '已滚动到元素' });
        }
        let dy = parseInt((cmd && cmd.dy) || 600, 10);
        if (!isFinite(dy)) dy = 600;
        dy = Math.max(-2400, Math.min(2400, dy));
        const beforeWin = Math.round(window.scrollY || 0);
        try { window.scrollBy(0, dy); } catch (e) {}
        const afterWin = Math.round(window.scrollY || 0);
        let where = '页面';
        let moved = afterWin - beforeWin;
        if (moved === 0) {
          // 整页不可滚动时（常见于表单/弹层内部滚动），改滚视口中心的可滚动容器。
          const sc = agentScroller();
          if (sc) {
            const before = Math.round(sc.scrollTop || 0);
            sc.scrollTop = before + dy;
            const after = Math.round(sc.scrollTop || 0);
            moved = after - before;
            where = '内部容器' + (sc.id ? '#' + sc.id : '');
          }
        }
        if (moved === 0) {
          return JSON.stringify({
            ok: true,
            moved: 0,
            detail: '已到顶/到底或不可滚动；请直接读取元素而不是继续滚动'
          });
        }
        return JSON.stringify({ ok: true, moved: moved, detail: '滚动 ' + moved + 'px（' + where + '）' });
      }
      if (action === 'extract') {
        const src = el || document.body || document.documentElement;
        let text = agentText(src.innerText || src.textContent || '');
        const total = text.length;
        const cap = 12000;
        const cut = total > cap;
        if (cut) text = text.slice(0, cap);
        const note = (el ? '已读取所选区域' : '已读取页面可见文本') + ' ' + Math.min(total, cap) + '/' + total + ' 字';
        return JSON.stringify({
          ok: true,
          text: text,
          totalChars: total,
          truncated: cut,
          detail: cut ? note + '（超出单次上限，可用 ref 读取具体区块）' : note
        });
      }
      return JSON.stringify({ ok: false, error: '不支持的动作：' + action });
    } catch (e) {
      return JSON.stringify({ ok: false, error: String(e && e.message ? e.message : e) });
    }
  };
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
