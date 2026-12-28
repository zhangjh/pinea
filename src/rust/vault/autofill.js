(() => {
  'use strict';
  try { if (window.top !== window) return; } catch (e) { return; }
  if (window.__qzVault) return;
  try { if (!/^https?:$/.test(location.protocol)) return; } catch (e) { return; }

  const q = window.__qzVault = { version: 1 };
  // Bridge transport: `window.open` is intercepted by the shell's new-window
  // handler and denied, which has no side effect on the document. A cancelled
  // top-level navigation (`location.href`) still fires `beforeunload` and
  // drops keyboard focus in WebView2, which breaks typing on login pages.
  // WebKitGTK (Linux) blocks programmatic window.open, so keep navigation there.
  const nativeOpen = typeof window.open === 'function' ? window.open.bind(window) : null;
  const useNavTransport = !nativeOpen || /Linux/.test(navigator.userAgent || '');
  const send = (t, data) => {
    try {
      const url = 'pinea-bridge://vault?d=' + encodeURIComponent(JSON.stringify(Object.assign({ t }, data || {})));
      if (useNavTransport) window.location.href = url;
      else nativeOpen(url, '_blank');
    } catch (e) {}
  };
  const isInput = (el) => !!el && el.tagName === 'INPUT';
  const visible = (el) => {
    if (!el || el.disabled || el.readOnly) return false;
    try {
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) return false;
      const s = getComputedStyle(el);
      return s.visibility !== 'hidden' && s.display !== 'none';
    } catch (e) { return false; }
  };
  const visiblePasswords = () => Array.from(document.querySelectorAll('input[type="password"]')).filter(visible);
  const isNewPassword = (el) => ((el.getAttribute && el.getAttribute('autocomplete')) || '').toLowerCase().indexOf('new-password') !== -1;

  /* ---------- cross-document credential handoff ---------- */
  // 表单提交会立刻触发顶层导航，可能把同一任务的 pinea-bridge 导航顶掉导致
  // Rust 收不到 submit 时同步发出的 cred。因此提交瞬间把凭据暂存 sessionStorage
  // （同源、同标签，随标签关闭销毁），由同源新文档在加载后带走并立刻删除；
  // 跨域重定向读不到该键，等同于不生效。
  const CRED_KEY = '__pinea_vcred';
  let carried = null;
  try {
    const raw = sessionStorage.getItem(CRED_KEY);
    if (raw) {
      sessionStorage.removeItem(CRED_KEY);
      const c = JSON.parse(raw);
      if (c && typeof c.p === 'string' && c.p && c.p.length <= 1024 && typeof c.at === 'number' && Date.now() - c.at >= 0 && Date.now() - c.at <= 30000) {
        carried = { u: typeof c.u === 'string' ? c.u.slice(0, 320) : '', p: c.p };
      }
    }
  } catch (e) {}
  let armedAt = 0;
  function stashCred() {
    try {
      const all = visiblePasswords();
      const pws = all.filter((p) => !isNewPassword(p) || all.length === 1);
      const pw = pws.find((p) => (p.value || '').length > 0);
      if (!pw) return;
      const value = pw.value || '';
      if (!value || value.length > 1024) return;
      const uf = findUserField(pw);
      const username = uf ? (uf.value || '') : '';
      if (username.length > 320) return;
      armedAt = Date.now();
      sessionStorage.setItem(CRED_KEY, JSON.stringify({ u: username, p: value, at: armedAt }));
    } catch (e) {}
  }
  window.addEventListener('pagehide', () => {
    // 没有提交动作的离页（点链接等）：清掉可能残留的暂存。
    if (!armedAt) { try { sessionStorage.removeItem(CRED_KEY); } catch (e) {} }
  }, true);

  function findUserField(pw) {
    const scope = (pw.form || pw.closest('form') || document);
    const inputs = Array.from(scope.querySelectorAll('input'));
    const idx = inputs.indexOf(pw);
    const ok = (el) => {
      if (!visible(el)) return false;
      const t = (el.getAttribute('type') || 'text').toLowerCase();
      const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
      if (ac.indexOf('one-time-code') !== -1) return false;
      return t === 'text' || t === 'email' || t === 'tel' || t === '' || ac === 'username' || ac === 'email';
    };
    for (let i = idx - 1; i >= 0; i--) {
      if (ok(inputs[i])) return inputs[i];
    }
    for (let i = 0; i < inputs.length; i++) {
      if (inputs[i] !== pw && ok(inputs[i])) return inputs[i];
    }
    return null;
  }

  function findOtpField(scope) {
    const root = scope || document;
    const cands = Array.from(root.querySelectorAll('input'));
    for (const el of cands) {
      if (!visible(el)) continue;
      const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
      const nm = ((el.getAttribute('name') || '') + ' ' + (el.getAttribute('id') || '') + ' ' + (el.getAttribute('placeholder') || '')).toLowerCase();
      const type = (el.getAttribute('type') || 'text').toLowerCase();
      if (type === 'password' || type === 'email') continue;
      if (ac === 'one-time-code' || /otp|one[-_ ]?time|验证码|两步|2fa|totp|auth ?code/.test(nm)) return el;
    }
    return null;
  }

  function setValue(el, value) {
    try {
      const proto = Object.getPrototypeOf(el);
      const desc = Object.getOwnPropertyDescriptor(proto, 'value') || Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
      if (desc && desc.set) desc.set.call(el, value);
      else el.value = value;
    } catch (e) { try { el.value = value; } catch (e2) {} }
    try { el.dispatchEvent(new Event('input', { bubbles: true })); } catch (e) {}
    try { el.dispatchEvent(new Event('change', { bubbles: true })); } catch (e) {}
  }

  function fillField(field, entry) {
    const form = (field && (field.form || field.closest('form'))) || document;
    let pw = null;
    let user = null;
    if (field && isInput(field) && (field.type || '').toLowerCase() === 'password') {
      pw = field;
      user = findUserField(pw);
    } else if (field && isInput(field)) {
      user = field;
      pw = Array.from(form.querySelectorAll('input[type="password"]')).find(visible) || null;
    } else {
      pw = visiblePasswords().find((p) => !isNewPassword(p)) || visiblePasswords()[0] || null;
      user = pw ? findUserField(pw) : Array.from(form.querySelectorAll('input')).find((el) => {
        const t = (el.getAttribute('type') || 'text').toLowerCase();
        return (t === 'email' || t === 'text') && visible(el);
      });
    }
    if (!pw && !user) return false;
    if (user) setValue(user, entry.username || '');
    if (pw) {
      setValue(pw, entry.password || '');
      if (entry.otp) {
        const otp = findOtpField(form);
        if (otp && otp !== pw) setValue(otp, entry.otp);
      }
    }
    return true;
  }

  /* ---------- dropdown ---------- */
  let menuHost = null;
  let pending = null; // { id, field }
  let seq = 0;
  let lastQueryAt = 0;

  function hideMenu() {
    if (menuHost && menuHost.parentNode) menuHost.parentNode.removeChild(menuHost);
    menuHost = null;
  }

  function showMenu(field, items) {
    hideMenu();
    if (!items || !items.length) return;
    let rect;
    try { rect = field.getBoundingClientRect(); } catch (e) { return; }
    const host = document.createElement('div');
    host.setAttribute('data-pinea-vault', '1');
    host.style.cssText = 'all:initial;position:fixed;z-index:2147483647;';
    const root = host.attachShadow ? host.attachShadow({ mode: 'closed' }) : host;
    const wrap = document.createElement('div');
    wrap.style.cssText = 'font:13px/1.4 -apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;color:#1f2a24;background:#fff;border:1px solid #d6ddd8;border-radius:10px;box-shadow:0 8px 28px rgba(15,30,22,.18),0 1px 3px rgba(15,30,22,.12);overflow:hidden;min-width:220px;max-width:360px;padding:4px;box-sizing:border-box;';
    for (const it of items) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.style.cssText = 'display:flex;width:100%;align-items:center;gap:8px;padding:8px 9px;border:0;border-radius:7px;background:transparent;color:inherit;font:inherit;text-align:left;cursor:pointer;';
      const badge = document.createElement('span');
      badge.style.cssText = 'flex:none;width:22px;height:22px;border-radius:6px;background:#e7f1ea;color:#2f6b4f;display:inline-flex;align-items:center;justify-content:center;font-weight:700;font-size:12px;';
      badge.textContent = '🔑';
      const text = document.createElement('span');
      text.style.cssText = 'flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;';
      if (it.action === 'unlock') {
        text.textContent = '解锁保险库并填充密码';
      } else {
        text.textContent = (it.username || '（无用户名）') + ' · ' + (it.domain || '');
      }
      btn.appendChild(badge);
      btn.appendChild(text);
      btn.addEventListener('mouseenter', () => { btn.style.background = '#eef5f0'; });
      btn.addEventListener('mouseleave', () => { btn.style.background = 'transparent'; });
      btn.addEventListener('mousedown', (e) => { e.preventDefault(); });
      btn.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (it.action === 'unlock') {
          const id = 'u' + (++seq);
          pending = { id, field };
          hideMenu();
          send('unlock', { id });
          return;
        }
        if (fillField(field, it)) {
          send('used', { eid: it.id });
        }
        hideMenu();
      });
      wrap.appendChild(btn);
    }
    root.appendChild(wrap);
    (document.documentElement || document.body).appendChild(host);
    menuHost = host;
    const vw = window.innerWidth || document.documentElement.clientWidth || 0;
    const vh = window.innerHeight || document.documentElement.clientHeight || 0;
    const w = Math.min(Math.max(rect.width, 240), 360);
    let left = rect.left;
    if (left + w + 8 > vw) left = Math.max(8, vw - w - 8);
    host.style.left = Math.max(4, left) + 'px';
    try {
      const h = wrap.offsetHeight || 44 * items.length + 8;
      let top = rect.bottom + 6;
      if (top + h > vh - 8) top = Math.max(8, rect.top - h - 6);
      host.style.top = top + 'px';
    } catch (e) {}
  }

  function maybeQuery(field) {
    const now = Date.now();
    if (now - lastQueryAt < 1200) return;
    lastQueryAt = now;
    const id = 'q' + (++seq);
    pending = { id, field };
    send('q', { id });
  }

  q.receive = (id, data) => {
    if (!pending || pending.id !== id) return;
    const field = pending.field;
    pending = null;
    if (!data) return;
    if (data.closed) { hideMenu(); return; }
    if (data.locked) {
      if (document.contains(field)) showMenu(field, [{ action: 'unlock' }]);
      return;
    }
    if (!data.entries || !data.entries.length) { hideMenu(); return; }
    if (document.contains(field)) showMenu(field, data.entries);
  };

  /* ---------- focus / query ---------- */
  document.addEventListener('focusin', (e) => {
    if (!e.isTrusted) return;
    const t = e.target;
    if (!isInput(t)) return;
    const type = (t.getAttribute('type') || 'text').toLowerCase();
    if (type === 'password') {
      if (!isNewPassword(t)) maybeQuery(t);
      return;
    }
    if (type === 'text' || type === 'email' || type === 'tel') {
      const scope = t.form || document;
      const pw = Array.from(scope.querySelectorAll('input[type="password"]')).find((p) => visible(p) && !isNewPassword(p));
      if (pw) maybeQuery(t);
    }
  }, true);

  document.addEventListener('focusout', (e) => {
    if (!menuHost) return;
    // 延迟收起，允许点击菜单项（菜单点击在 mousedown 阻止了默认失焦）
    setTimeout(() => { hideMenu(); }, 180);
  }, true);
  document.addEventListener('scroll', () => hideMenu(), true);
  window.addEventListener('resize', () => hideMenu());

  /* ---------- credential capture ---------- */
  let credTimer = 0;
  let lastCred = { u: '', p: '', at: 0 };

  function sendCred() {
    const pws = visiblePasswords().filter((p) => !isNewPassword(p) || visiblePasswords().length === 1);
    const pw = pws.find((p) => (p.value || '').length > 0);
    if (!pw) return;
    const value = pw.value || '';
    if (!value || value.length > 1024) return;
    const uf = findUserField(pw);
    const username = uf ? (uf.value || '') : '';
    if (username.length > 320) return;
    const now = Date.now();
    if (lastCred.u === username && lastCred.p === value && now - lastCred.at < 60000) return;
    lastCred = { u: username, p: value, at: now };
    send('cred', { u: username, p: value });
  }

  function scheduleCred(delay) {
    clearTimeout(credTimer);
    credTimer = setTimeout(sendCred, delay == null ? 450 : delay);
  }

  document.addEventListener('input', (e) => {
    const t = e.target;
    if (!isInput(t)) return;
    const type = (t.getAttribute('type') || 'text').toLowerCase();
    if (type === 'password') {
      if (!isNewPassword(t)) scheduleCred(450);
      return;
    }
    if (type === 'text' || type === 'email' || type === 'tel') {
      const scope = t.form || document;
      if (scope.querySelector('input[type="password"]')) scheduleCred(250);
    }
  }, true);

  document.addEventListener('change', (e) => {
    const t = e.target;
    if (!isInput(t)) return;
    const type = (t.getAttribute('type') || 'text').toLowerCase();
    if (type === 'password' && !isNewPassword(t)) sendCred();
  }, true);

  /* ---------- login success watcher (SPA / no reload) ---------- */
  let watchTimer = 0;
  function watchLoginSuccess() {
    if (watchTimer) return;
    const startHref = location.href;
    const start = Date.now();
    const tick = () => {
      const hasPw = visiblePasswords().length > 0;
      const hrefChanged = location.href !== startHref;
      const elapsed = Date.now() - start;
      if ((!hasPw && elapsed > 450) || (hrefChanged && elapsed > 500)) {
        send('login-ok', {});
        watchTimer = 0;
        return;
      }
      if (elapsed > 12000) { watchTimer = 0; return; }
      watchTimer = setTimeout(tick, 400);
    };
    watchTimer = setTimeout(tick, 450);
  }

  document.addEventListener('submit', () => {
    if (visiblePasswords().length > 0) {
      sendCred();
      stashCred();
      watchLoginSuccess();
    }
  }, true);

  const isSubmitBtn = (btn) => {
    if (!btn) return false;
    const tag = btn.tagName;
    if (tag === 'INPUT') return /^(submit|image)$/i.test(btn.type || '');
    if (tag === 'BUTTON') return (btn.getAttribute('type') || 'submit').toLowerCase() === 'submit';
    return false;
  };

  document.addEventListener('click', (e) => {
    if (visiblePasswords().length === 0) return;
    const t = e.target;
    const btn = t && t.closest && t.closest('button,input[type="submit"],input[type="button"],[role="button"]');
    if (btn) {
      if (isSubmitBtn(btn)) stashCred();
      setTimeout(sendCred, 120);
      setTimeout(watchLoginSuccess, 180);
    }
  }, true);

  document.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && visiblePasswords().length > 0) {
      stashCred();
      setTimeout(sendCred, 120);
      setTimeout(watchLoginSuccess, 180);
    }
  }, true);

  /* ---------- save / update toast (top-right, non-blocking) ---------- */
  // 页面内右上角浮动卡片：不铺遮罩、不阻断页面操作；只展示站点/用户名和按钮，
  // 不包含明文密码。保存与解锁决定由 Rust 侧按 current_url 校验 token 后做出。
  // 使用 open shadow root 以便自动化测试点击按钮；DOM 中没有任何秘密。
  const SAVE_CSS = `
    :host { all: initial; }
    * { box-sizing: border-box; }
    .card { position: relative; width: 328px; max-width: calc(100vw - 24px); background: #fff; color: #1b211d;
      border: 1px solid rgba(27,33,29,.12); border-radius: 14px;
      box-shadow: 0 14px 36px rgba(15,30,22,.2), 0 2px 6px rgba(15,30,22,.08);
      font: 13px/1.45 -apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", "Segoe UI", sans-serif;
      -webkit-font-smoothing: antialiased; text-align: left; pointer-events: auto;
      animation: qzSaveIn .22s cubic-bezier(.2,.9,.3,1.05); }
    @keyframes qzSaveIn { from { opacity: 0; transform: translateY(-8px) scale(.98); } to { opacity: 1; transform: none; } }
    .head { display: flex; align-items: flex-start; gap: 9px; padding: 12px 12px 0; }
    .card.done .head { padding-bottom: 12px; }
    .ico { flex: none; width: 28px; height: 28px; border-radius: 8px; background: #e2efe7; color: #2f6b4f;
      display: flex; align-items: center; justify-content: center; }
    .ico svg { width: 15px; height: 15px; display: block; }
    .ico.warn { background: #fbf1dd; color: #b0771c; }
    .copy { min-width: 0; flex: 1; padding-right: 18px; }
    .card.done .copy { padding-right: 0; }
    .title { font-size: 13px; font-weight: 600; line-height: 1.35; color: #1b211d; }
    .sub { margin-top: 2px; font-size: 11.5px; color: #7c847e; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .body { padding: 8px 12px 11px; }
    .hint { font-size: 11.5px; color: #7c847e; }
    .msg { margin-top: 4px; font-size: 11.5px; color: #b4453a; line-height: 1.45; }
    .msg:empty { display: none; }
    .actions { display: flex; justify-content: flex-end; gap: 6px; margin-top: 10px; }
    .btn { height: 28px; padding: 0 11px; border-radius: 8px; border: 1px solid rgba(27,33,29,.14); background: #fff;
      color: #1b211d; font-family: inherit; font-size: 12px; font-weight: 500; line-height: 1; cursor: pointer;
      transition: background .12s ease, border-color .12s ease; white-space: nowrap; }
    .btn:hover { background: #f6f5f1; }
    .btn.primary { background: #2f6b4f; border-color: #2f6b4f; color: #fff; }
    .btn.primary:hover { background: #245840; border-color: #245840; }
    .btn:disabled { opacity: .62; cursor: default; }
    .x { position: absolute; top: 8px; right: 8px; width: 22px; height: 22px; padding: 0; border: 0; border-radius: 6px;
      background: transparent; color: #8a928c; display: flex; align-items: center; justify-content: center; cursor: pointer; }
    .x:hover { background: #f1f0eb; color: #1b211d; }
    .x:disabled { opacity: .5; cursor: default; }
    .x svg { width: 12px; height: 12px; display: block; }
  `;
  const SVG_ATTR = 'viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"';
  const SVG_KEY = '<svg ' + SVG_ATTR + '><circle cx="8" cy="15.5" r="3.5"/><path d="M10.5 13L19 4.5"/><path d="M15.5 8l3 3"/><path d="M12.5 11l2 2"/></svg>';
  const SVG_CHECK = '<svg ' + SVG_ATTR + '><path d="M5 12.5l4.2 4.2L19 7"/></svg>';
  const SVG_X = '<svg ' + SVG_ATTR + '><path d="M6 6l12 12M18 6L6 18"/></svg>';
  const escHtml = (v) => String(v == null ? '' : v).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const originLabel = (origin, host) => {
    try {
      if (origin) {
        const u = new URL(origin);
        if (u.origin !== 'null' && u.host) return u.host;
      }
    } catch (e) {}
    return host || origin || '';
  };

  let saveHost = null;
  let saveRoot = null;
  let saveState = null;
  let saveHideTimer = 0;

  function hideSaveToast() {
    if (saveHideTimer) { clearTimeout(saveHideTimer); saveHideTimer = 0; }
    if (saveHost && saveHost.parentNode) saveHost.parentNode.removeChild(saveHost);
    saveHost = null;
    saveRoot = null;
    saveState = null;
  }

  function saveCardHtml(s) {
    const site = originLabel(s.origin, s.host);
    const who = s.username || '（无用户名）';
    if (s.done) {
      return '<div class="card done" role="status"><div class="head">' +
        '<div class="ico">' + SVG_CHECK + '</div>' +
        '<div class="copy"><div class="title">' + (s.updated ? '已更新密码' : '已保存密码') + '</div>' +
        '<div class="sub">' + escHtml(site) + ' · ' + escHtml(who) + '</div></div></div></div>';
    }
    const isUpdate = s.mode === 'update';
    const locked = s.locked;
    const title = isUpdate ? '更新已保存的密码？' : '保存密码到保险库？';
    const confirmText = locked
      ? (s.busy ? '解锁中…' : '解锁并保存')
      : (s.busy ? '保存中…' : (isUpdate ? '更新密码' : '保存密码'));
    const dis = s.busy ? ' disabled' : '';
    return '<div class="card" role="region" aria-label="密码保存提示">' +
      '<button type="button" class="x" data-save-act="dismiss" aria-label="关闭"' + dis + '>' + SVG_X + '</button>' +
      '<div class="head">' +
        '<div class="ico' + (locked ? ' warn' : '') + '">' + SVG_KEY + '</div>' +
        '<div class="copy"><div class="title">' + title + '</div>' +
        '<div class="sub">' + escHtml(site) + ' · ' + escHtml(who) + '</div></div>' +
      '</div>' +
      '<div class="body">' +
        (locked ? '<div class="hint">保险库已锁定，解锁后保存</div>' : '') +
        '<div class="msg">' + escHtml(s.msg || '') + '</div>' +
        '<div class="actions">' +
          '<button type="button" class="btn" data-save-act="dismiss"' + dis + '>不保存</button>' +
          '<button type="button" class="btn primary" data-save-act="' + (locked ? 'unlock' : 'confirm') + '"' + dis + '>' + confirmText + '</button>' +
        '</div>' +
      '</div></div>';
  }

  function renderSaveToast() {
    if (!saveRoot || !saveState) return;
    saveRoot.innerHTML = '<style>' + SAVE_CSS + '</style>' + saveCardHtml(saveState);
  }

  function onSaveToastClick(e) {
    const btn = e.target && e.target.closest ? e.target.closest('[data-save-act]') : null;
    if (!btn || btn.disabled || !saveState) return;
    e.preventDefault();
    e.stopPropagation();
    const act = btn.getAttribute('data-save-act');
    if (act === 'dismiss') {
      const token = saveState.token;
      hideSaveToast();
      send('save', { token, action: 'dismiss' });
    } else if (act === 'confirm' || act === 'unlock') {
      saveState.busy = true;
      saveState.msg = '';
      renderSaveToast();
      send('save', { token: saveState.token, action: act === 'confirm' ? 'save' : 'unlock' });
    }
  }

  q.showSave = (p) => {
    if (!p || typeof p.token !== 'string' || !p.token) return;
    if (saveState && saveState.token === p.token && saveHost) return;
    hideSaveToast();
    const host = document.createElement('div');
    host.setAttribute('data-pinea-vault', 'save');
    host.style.cssText = 'all:initial;position:fixed;top:12px;right:12px;z-index:2147483647;pointer-events:none;';
    const root = host.attachShadow ? host.attachShadow({ mode: 'open' }) : host;
    root.addEventListener('click', onSaveToastClick);
    ['pointerdown', 'mousedown', 'mouseup', 'dblclick', 'keydown', 'keyup', 'keypress'].forEach((ev) => {
      host.addEventListener(ev, (e) => e.stopPropagation());
    });
    saveHost = host;
    saveRoot = root;
    saveState = {
      token: p.token,
      mode: p.mode === 'update' ? 'update' : 'save',
      origin: typeof p.origin === 'string' ? p.origin : '',
      host: typeof p.host === 'string' ? p.host : '',
      username: typeof p.username === 'string' ? p.username : '',
      locked: !!p.locked,
      canOsUnlock: !!p.canOsUnlock,
      busy: false,
      done: false,
      updated: false,
      msg: '',
    };
    renderSaveToast();
    (document.documentElement || document.body).appendChild(host);
  };

  q.saveResult = (token, res) => {
    if (!saveState || saveState.token !== token || !res) return;
    if (res.dismissed) { hideSaveToast(); return; }
    if (res.done) {
      if (res.ok === false) {
        saveState.busy = false;
        saveState.msg = res.msg || '保存失败';
        renderSaveToast();
        return;
      }
      if (res.hideNow) { hideSaveToast(); return; }
      saveState.busy = false;
      saveState.done = true;
      saveState.updated = !!res.updated;
      saveState.msg = '';
      renderSaveToast();
      if (saveHideTimer) clearTimeout(saveHideTimer);
      saveHideTimer = setTimeout(hideSaveToast, 1700);
      return;
    }
    saveState.busy = false;
    if (res.locked) saveState.locked = true;
    saveState.msg = res.msg || '';
    renderSaveToast();
  };

  /* ---------- hooks called from Rust ---------- */
  if (carried) {
    let sentCarried = false;
    const fire = () => {
      if (sentCarried) return;
      sentCarried = true;
      setTimeout(() => {
        try {
          send('landed', { u: carried.u, p: carried.p, hp: visiblePasswords().length > 0 });
        } catch (e) {}
      }, 260);
    };
    if (document.readyState === 'complete') fire();
    else window.addEventListener('load', fire, { once: true });
    setTimeout(fire, 3000);
  }

  q.reportAfterLoad = () => {
    setTimeout(() => { send('loaded', { hp: visiblePasswords().length > 0 }); }, 260);
  };

  q.hasVisiblePassword = () => visiblePasswords().length > 0;

  q.fillNow = (entries) => {
    if (!entries || !entries.length) return false;
    const ok = fillField(null, entries[0]);
    if (ok) send('used', { eid: entries[0].id });
    return ok;
  };
})();
