/// Script injected at document start into every page webview.
/// It never touches page globals other than a single `window.__qz` namespace.
pub const PROBE_JS: &str = r##"
(() => {
  if (window.__qz) return;
  const q = window.__qz = { media: false, dirty: false, _fq: '', _fi: -1, _ranges: [] };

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
    media: !!q.media, dirty: !!q.dirty,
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


/// Page -> shell bridge. Signals are sent as blocked `qizhi-bridge://` iframe navigations,
/// which do not need Tauri IPC access for remote origins.
pub const BRIDGE_JS: &str = r##"
(() => {
  if (window.__qzBridge) return;
  window.__qzBridge = true;
  const send = (kind, data) => {
    try {
      // Top-level navigation is intercepted and cancelled in Rust. Unlike an iframe
      // this is not blocked by page CSP (frame-src), and the page stays in place.
      window.location.href = 'qizhi-bridge://' + kind + '?d=' + encodeURIComponent(JSON.stringify(data || {}));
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
