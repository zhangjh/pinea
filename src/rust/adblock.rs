//! Built-in ad & tracker blocking.
//!
//! Generic engine only (no per-site / per-service special cases):
//! - Network filtering: adblock-rust (Brave's engine) over EasyList,
//!   EasyPrivacy and the AdGuard Chinese list. Full ABP/uBO syntax is
//!   honoured: `$domain=`, `$third-party`, `$important`, regex rules,
//!   exceptions, `@@||host^$document` etc.
//! - Cosmetic filtering: engine site-specific / procedural hide rules, a
//!   document-start CSS sheet with the generic selectors, uBO scriptlets
//!   (`##+js`) executed by the engine's injected-script builder, and a small
//!   in-page runtime for procedural / action filters (`:has-text`,
//!   `:upward`, `:style`, `:remove`, ...).
//! - Platform-native request blocking: WKContentRuleList on macOS (rules
//!   converted by adblock-rust's content-blocking exporter, split across
//!   several lists, compiled once and reused from WKContentRuleListStore),
//!   WebView2 WebResourceRequested on Windows.
//! - Cookie-consent banner auto-reject / hide (heuristic, in the guard).
//!
//! A small seed host list is kept in the guard script for the defensive
//! fetch/XHR wrapper (and as an offline fallback before lists are cached).
//! Per-site allowlist and the global toggle live in settings.

/// Ad / tracker host suffixes blocked by the defensive script guard.
/// The full lists (the engine) cover far more; this seed only feeds the
/// in-page fetch/XHR wrapper and works before any list is cached.
pub const BLOCKED_HOSTS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "googletagservices.com",
    "google-analytics.com",
    "analytics.google.com",
    "adnxs.com",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "amazon-adsystem.com",
    "adsrvr.org",
    "rubiconproject.com",
    "pubmatic.com",
    "openx.net",
    "smartadserver.com",
    "adform.net",
    "yieldmo.com",
    "sharethrough.com",
    "teads.tv",
    "moatads.com",
    "scorecardresearch.com",
    "quantserve.com",
    "hotjar.com",
    "fullstory.com",
    "mixpanel.com",
    "segment.io",
    "amplitude.com",
    "bat.bing.com",
    "clarity.ms",
    "mc.yandex.ru",
    "hm.baidu.com",
    "cnzz.com",
    "umeng.com",
    "talkingdata.com",
];

/// Cosmetic seed selectors hidden on every page (also valid with no lists).
pub const COSMETIC_SELECTORS: &[&str] = &[
    "ins.adsbygoogle",
    ".adsbygoogle",
    "[id^=\"google_ads_\"]",
    "[id^=\"div-gpt-ad\"]",
    ".ad-banner",
    ".ad-container",
    ".ads-container",
    ".advertisement",
    "[class*=\"ad-slot\"]",
    "[data-ad-slot]",
    "iframe[src*=\"doubleclick\"]",
    "iframe[src*=\"googlesyndication\"]",
];

/// True when `host` equals a blocked suffix or is a subdomain of one.
#[cfg(test)]
pub fn host_blocked(host: &str) -> bool {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    BLOCKED_HOSTS
        .iter()
        .any(|b| h == *b || h.ends_with(&format!(".{b}")))
}

/// True when the page host is on the user's adblock allowlist (exact host or
/// subdomain of an allowlisted domain).
pub fn host_allowlisted(host: &str, allowlist: &[String]) -> bool {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    allowlist.iter().any(|d| {
        let d = d.trim().trim_end_matches('.').to_ascii_lowercase();
        !d.is_empty() && (h == d || h.ends_with(&format!(".{d}")))
    })
}

/// Live copy of the adblock settings, kept in sync by the shell whenever
/// settings load or change. Native interception consults this per request /
/// per navigation, so toggling the switch or editing the allowlist applies
/// to already-open tabs instead of only to tabs created afterwards.
static LIVE_SETTINGS: std::sync::RwLock<(bool, Vec<String>)> =
    std::sync::RwLock::new((true, Vec::new()));

pub fn set_live_settings(enabled: bool, allowlist: Vec<String>) {
    if let Ok(mut g) = LIVE_SETTINGS.write() {
        *g = (enabled, allowlist);
    }
}

/// Whether blocking applies to `page_url` under the live settings.
pub fn applies_live(page_url: &str) -> bool {
    let (enabled, allowlist) = LIVE_SETTINGS
        .read()
        .map(|g| (g.0, g.1.clone()))
        .unwrap_or((true, Vec::new()));
    applies(enabled, page_url, &allowlist)
}

/// Whether blocking applies to a page at all: globally enabled and the page
/// host is not on the user's allowlist.
pub fn applies(enabled: bool, page_url: &str, allowlist: &[String]) -> bool {
    if !enabled {
        return false;
    }
    let host = url::Url::parse(page_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default();
    !host.is_empty() && !host_allowlisted(&host, allowlist)
}

/// Build the document-start guard script for a page, or `None` when blocking
/// is disabled globally or the page host is allowlisted.
pub fn guard_script(enabled: bool, page_url: &str, allowlist: &[String]) -> Option<String> {
    // Always inject: the script gates itself on the *current* page host at
    // document start, so navigating between allowlisted and normal sites in
    // the same tab behaves correctly. Site-specific cosmetic rules are bound
    // to the initial host and only applied while the tab stays on it.
    let initial_host = url::Url::parse(page_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();
    if initial_host.is_empty() {
        return None;
    }
    let allow_json = serde_json::to_string(allowlist).unwrap_or_else(|_| "[]".into());
    let hosts_json = serde_json::to_string(BLOCKED_HOSTS).unwrap_or_else(|_| "[]".into());

    let rs = rules();
    let cosmetic = rs.cosmetic_for(page_url);

    // Cosmetic CSS: seeds + generic list selectors + engine site rules
    // (which also include the engine's non-class/id generic rules).
    let mut selectors: Vec<String> = COSMETIC_SELECTORS.iter().map(|s| s.to_string()).collect();
    if !cosmetic.generichide {
        selectors.extend(rs.generic_selectors.iter().cloned());
    }
    let clean = |mut v: Vec<String>| -> String {
        v.retain(|sel| {
            !sel.contains('`')
                && !sel.contains("${")
                && !sel.contains("</")
                && !sel.contains('{')
                && !sel.contains('}')
                && !cosmetic.exceptions.contains(sel)
        });
        v.sort();
        v.dedup();
        v.chunks(200)
            .map(|chunk| format!("{} {{ display: none !important; }}", chunk.join(",\n")))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let css = clean(selectors);
    // Site-specific hide rules only apply while the tab stays on the
    // initial host (the guard script checks at document start).
    let site_css = clean(cosmetic.hide_selectors.iter().cloned().collect());

    // Procedural / action filters: the engine hands out JSON-encoded objects.
    let proc: Vec<serde_json::Value> = cosmetic
        .procedural_actions
        .iter()
        .map(|raw| {
            serde_json::from_str::<serde_json::Value>(raw)
                .unwrap_or_else(|_| serde_json::Value::String(raw.clone()))
        })
        .collect();
    let proc_json = serde_json::to_string(&proc).unwrap_or_else(|_| "[]".into());

    let mut js = GUARD_JS
        .replace("__PINEA_AD_ENABLED__", if enabled { "true" } else { "false" })
        .replace("__PINEA_AD_ALLOWLIST__", &allow_json)
        .replace("__PINEA_AD_INITIAL_HOST__", &initial_host)
        .replace("__PINEA_AD_HOSTS__", &hosts_json)
        .replace("__PINEA_AD_CSS__", &css)
        .replace("__PINEA_AD_SITE_CSS__", &site_css)
        .replace("__PINEA_PROC_ACTIONS__", &proc_json);
    // Scriptlets last so their code cannot collide with our placeholders.
    js = js.replace("/*__PINEA_SCRIPTLETS__*/", &cosmetic.injected_script);
    Some(js)
}

const GUARD_JS: &str = r##"
(() => {
  if (window.__qzAdblock) return;
  // Gate on the current host: allowlisted pages get no guard at all, even
  // when the tab was created on a normal site (and vice versa).
  const ALLOWLIST = __PINEA_AD_ALLOWLIST__;
  const hostAllowed = ALLOWLIST.some((d) => {
    d = String(d).toLowerCase().replace(/\.$/, '');
    return d && (location.hostname === d || location.hostname.endsWith('.' + d));
  });
  if (!__PINEA_AD_ENABLED__ || hostAllowed) return;
  const INITIAL_HOST = '__PINEA_AD_INITIAL_HOST__';
  const onInitialHost = location.hostname === INITIAL_HOST || location.hostname.endsWith('.' + INITIAL_HOST);
  const HOSTS = __PINEA_AD_HOSTS__;
  const state = window.__qzAdblock = { blocked: 0, procedural: 0, enabled: true };
  const blockedHost = (h) => {
    if (!h) return false;
    h = String(h).toLowerCase().replace(/\.$/, '');
    return HOSTS.some((b) => h === b || h.endsWith('.' + b));
  };
  const blockedUrl = (u) => {
    if (!state.enabled) return false;
    try {
      const url = new URL(String(u), location.href);
      if (!/^https?:$/.test(url.protocol)) return false;
      // Never block same-site requests in the defensive wrapper.
      if (url.hostname === location.hostname) return false;
      return blockedHost(url.hostname);
    } catch (e) { return false; }
  };
  // Undo log for page-level changes: disable() replays it in reverse so
  // allowlisting / turning blocking off restores the current page in place
  // (without reloading, which would drop form input or an active call).
  const undos = [];
  let mo = null;
  let sweepTimer = 0;
  let stopTimer = 0;

  // --- network guard: fetch / XHR / beacon (seed domains) ---
  try {
    const origFetch = window.fetch;
    if (origFetch) {
      window.fetch = function (input, init) {
        const u = typeof input === 'string' ? input : (input && input.url);
        if (u && blockedUrl(u)) {
          state.blocked += 1;
          return Promise.reject(new TypeError('Blocked by Pinea adblock'));
        }
        return origFetch.apply(this, arguments);
      };
    }
  } catch (e) {}
  try {
    const origOpen = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function (method, url) {
      this.__qzBlocked = state.enabled && blockedUrl(url);
      return origOpen.apply(this, arguments);
    };
    const origSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.send = function () {
      if (this.__qzBlocked && state.enabled) {
        state.blocked += 1;
        try { this.abort(); } catch (e) {}
        return;
      }
      return origSend.apply(this, arguments);
    };
  } catch (e) {}
  try {
    if (navigator.sendBeacon) {
      const origBeacon = navigator.sendBeacon.bind(navigator);
      navigator.sendBeacon = function (url, data) {
        if (blockedUrl(url)) { state.blocked += 1; return true; }
        return origBeacon(url, data);
      };
    }
  } catch (e) {}

  // --- uBO scriptlets (site-specific: only on the initial host) ---
  if (onInitialHost) {
    try {
/*__PINEA_SCRIPTLETS__*/
    } catch (e) {}
  }

  // --- cosmetic filtering + dynamic element guard ---
  const CSS = `__PINEA_AD_CSS__`;
  const SITE_CSS = `__PINEA_AD_SITE_CSS__`;
  const injectCss = () => {
    if (!state.enabled) return;
    try {
      if (document.getElementById('__qz_adblock_css')) return;
      const s = document.createElement('style');
      s.id = '__qz_adblock_css';
      s.textContent = CSS;
      (document.head || document.documentElement).appendChild(s);
      if (SITE_CSS && onInitialHost) {
        const ss = document.createElement('style');
        ss.id = '__qz_adblock_site_css';
        ss.textContent = SITE_CSS;
        (document.head || document.documentElement).appendChild(ss);
      }
    } catch (e) {}
  };
  const scrub = (root) => {
    if (!state.enabled) return;
    try {
      root.querySelectorAll('img[src], iframe[src], script[src]').forEach((el) => {
        const src = el.getAttribute('src') || '';
        if (src && blockedUrl(src)) {
          state.blocked += 1;
          const oldDisplay = el.style.getPropertyValue('display');
          const oldPriority = el.style.getPropertyPriority('display');
          undos.push(() => {
            try {
              if (el.getAttribute('src') === null) el.setAttribute('src', src);
              if (oldDisplay) el.style.setProperty('display', oldDisplay, oldPriority);
              else el.style.removeProperty('display');
            } catch (e) {}
          });
          el.removeAttribute('src');
          el.style.display = 'none';
        }
      });
    } catch (e) {}
  };

  // --- procedural / action cosmetic filters ---
  const ACTIONS = onInitialHost ? __PINEA_PROC_ACTIONS__ : [];
  const regexArg = (s) => {
    s = String(s).trim();
    const m = /^\/(.*)\/([a-z]*)$/.exec(s);
    if (!m) return null;
    try { return new RegExp(m[1], m[2]); } catch (e) { return null; }
  };
  const stripQuotes = (s) => {
    s = String(s).trim();
    if (s.length >= 2 && ((s[0] === '"' && s[s.length - 1] === '"') || (s[0] === "'" && s[s.length - 1] === "'"))) {
      return s.slice(1, -1);
    }
    return s;
  };
  const textMatches = (el, arg) => {
    const t = el.innerText || el.textContent || '';
    const re = regexArg(arg);
    if (re) return re.test(t);
    return t.toLowerCase().indexOf(stripQuotes(arg).toLowerCase()) !== -1;
  };
  const attrMatches = (el, arg) => {
    if (!el.getAttribute) return false;
    let name = String(arg), val = null;
    const eq = name.indexOf('=');
    if (eq > 0) { val = name.slice(eq + 1).trim().replace(/^["']|["']$/g, ''); name = name.slice(0, eq).trim(); }
    let has = false;
    try { has = el.hasAttribute(name); } catch (e) { return false; }
    if (!has) return false;
    if (val === null) return true;
    const got = el.getAttribute(name) || '';
    const re = regexArg(val);
    if (re) return re.test(got);
    return got === stripQuotes(val);
  };
  const cssMatches = (el, arg, pseudo) => {
    const i = String(arg).indexOf(':');
    if (i < 0) return false;
    const prop = String(arg).slice(0, i).trim();
    const want = String(arg).slice(i + 1).trim();
    let got = '';
    try { got = getComputedStyle(el, pseudo).getPropertyValue(prop) || ''; } catch (e) { return false; }
    const re = regexArg(want);
    if (re) return re.test(got);
    const wanted = stripQuotes(want);
    if (got === wanted) return true;
    const a = parseFloat(got), b = parseFloat(wanted);
    return !isNaN(a) && a === b;
  };
  const applyOp = (nodes, op) => {
    const t = op && op.type, arg = op && op.arg;
    switch (t) {
      case 'css-selector': {
        const out = [];
        for (const n of nodes) {
          if (!n.querySelectorAll) continue;
          try { n.querySelectorAll(arg).forEach((e) => out.push(e)); } catch (e) {}
        }
        return out;
      }
      case 'has-text': return nodes.filter((el) => textMatches(el, arg));
      case 'matches-attr': return nodes.filter((el) => attrMatches(el, arg));
      case 'matches-css': return nodes.filter((el) => el.nodeType === 1 && cssMatches(el, arg, null));
      case 'matches-css-before': return nodes.filter((el) => el.nodeType === 1 && cssMatches(el, arg, '::before'));
      case 'matches-css-after': return nodes.filter((el) => el.nodeType === 1 && cssMatches(el, arg, '::after'));
      case 'matches-path': {
        const p = location.pathname + location.search;
        const re = regexArg(String(arg));
        if (re) return re.test(p) ? nodes : [];
        return p.indexOf(String(arg)) !== -1 ? nodes : [];
      }
      case 'min-text-length': {
        const n = parseInt(arg, 10);
        if (isNaN(n)) return nodes;
        return nodes.filter((el) => ((el.textContent || '').length >= n));
      }
      case 'upward': {
        const num = parseInt(arg, 10);
        const sel = String(arg).trim();
        const out = [];
        for (const el of nodes) {
          if (/^\d+$/.test(sel) && !isNaN(num)) {
            let cur = el;
            for (let i = 0; i < num && cur; i++) cur = cur.parentElement;
            if (cur) out.push(cur);
          } else if (el.closest) {
            const c = el.closest(sel);
            if (c) out.push(c);
          }
        }
        return out;
      }
      case 'xpath': {
        const out = [];
        for (const n of nodes) {
          try {
            const r = document.evaluate(arg, n, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
            for (let i = 0; i < r.snapshotLength; i++) out.push(r.snapshotItem(i));
          } catch (e) {}
        }
        return out;
      }
      default: return nodes;
    }
  };
  const runAction = (els, action) => {
    if (!state.enabled) return;
    for (const el of els) {
      if (!el || el.nodeType !== 1) continue;
      try {
        if (!action) {
          if (el.style.getPropertyValue('display') !== 'none') {
            const oldDisplay = el.style.getPropertyValue('display');
            const oldPriority = el.style.getPropertyPriority('display');
            undos.push(() => {
              try {
                if (oldDisplay) el.style.setProperty('display', oldDisplay, oldPriority);
                else el.style.removeProperty('display');
              } catch (e) {}
            });
            state.procedural += 1;
            el.style.setProperty('display', 'none', 'important');
          }
        } else if (action.type === 'remove') {
          const parent = el.parentNode;
          const next = el.nextSibling;
          el.remove();
          undos.push(() => {
            try { if (parent && !el.parentNode) parent.insertBefore(el, next); } catch (e) {}
          });
          state.procedural += 1;
        } else if (action.type === 'style') {
          const oldCss = el.style.cssText;
          if (oldCss.indexOf(action.arg) === -1) {
            el.style.cssText = oldCss + ';' + action.arg;
            undos.push(() => { try { el.style.cssText = oldCss; } catch (e) {} });
            state.procedural += 1;
          }
        } else if (action.type === 'remove-attr') {
          if (el.hasAttribute(action.arg)) {
            const oldVal = el.getAttribute(action.arg);
            el.removeAttribute(action.arg);
            undos.push(() => { try { el.setAttribute(action.arg, oldVal); } catch (e) {} });
            state.procedural += 1;
          }
        } else if (action.type === 'remove-class') {
          if (el.classList.contains(action.arg)) {
            const oldClass = el.getAttribute('class');
            el.classList.remove(action.arg);
            undos.push(() => {
              try {
                if (oldClass === null) el.removeAttribute('class');
                else el.setAttribute('class', oldClass);
              } catch (e) {}
            });
            state.procedural += 1;
          }
        }
      } catch (e) {}
    }
  };
  const runProcedural = () => {
    if (!state.enabled || !ACTIONS || !ACTIONS.length) return;
    for (const f of ACTIONS) {
      try {
        let nodes = [document];
        for (const op of (f.selector || [])) nodes = applyOp(nodes, op);
        if (nodes.length) runAction(nodes, f.action || null);
      } catch (e) {}
    }
  };

  // --- cookie-consent banners: prefer clicking "reject", else hide ---
  const REJECT_TEXT = /^(reject all|reject|decline|refuse|only necessary|necessary only|拒绝|全部拒绝|仅必要|只接受必要)$/i;
  const BANNER_SEL = '[id*="cookie" i], [class*="cookie" i], [id*="consent" i], [class*="consent" i], [id*="gdpr" i], [class*="gdpr" i]';
  const handleBanners = () => {
    if (!state.enabled) return;
    try {
      document.querySelectorAll(BANNER_SEL).forEach((el) => {
        if (el.__qzConsentDone) return;
        const style = getComputedStyle(el);
        if (style.display === 'none' || style.visibility === 'hidden') return;
        const rect = el.getBoundingClientRect();
        if (rect.width < 200 || rect.height < 40) return;
        let clicked = false;
        el.querySelectorAll('button, a, [role="button"]').forEach((b) => {
          if (clicked) return;
          const t = (b.textContent || '').trim();
          if (REJECT_TEXT.test(t)) { b.click(); clicked = true; }
        });
        el.__qzConsentDone = true;
        if (!clicked) {
          const oldDisplay = el.style.getPropertyValue('display');
          const oldPriority = el.style.getPropertyPriority('display');
          undos.push(() => {
            try {
              if (oldDisplay) el.style.setProperty('display', oldDisplay, oldPriority);
              else el.style.removeProperty('display');
            } catch (e) {}
          });
          el.style.display = 'none';
        }
      });
    } catch (e) {}
  };

  let scheduled = false;
  const sweep = () => {
    scheduled = false;
    if (!state.enabled) return;
    scrub(document);
    handleBanners();
    runProcedural();
  };
  const schedule = () => {
    if (!state.enabled || scheduled) return;
    scheduled = true;
    sweepTimer = setTimeout(sweep, 120);
  };
  const start = () => {
    if (!state.enabled) return;
    injectCss();
    sweep();
    try {
      mo = new MutationObserver((muts) => {
        if (!state.enabled) return;
        for (const m of muts) {
          m.addedNodes.forEach((n) => {
            if (n.nodeType === 1) scrub(n.parentElement || document);
          });
        }
        schedule();
      });
      mo.observe(document.documentElement, { childList: true, subtree: true });
      // Stop watching after a while so long-lived tabs do not keep paying
      // for DOM mutation callbacks; applied filters remain in effect.
      stopTimer = setTimeout(() => { if (mo) mo.disconnect(); }, 120000);
    } catch (e) {}
  };
  // Live settings change (toggle off / allowlist add): stop blocking and undo
  // page-level hiding in this document without a reload. Rust removes
  // `window.__qzAdblock`, so a later settings change can re-run the guard.
  state.disable = () => {
    try {
      state.enabled = false;
      if (sweepTimer) { clearTimeout(sweepTimer); sweepTimer = 0; }
      if (stopTimer) { clearTimeout(stopTimer); stopTimer = 0; }
      if (mo) { try { mo.disconnect(); } catch (e) {} mo = null; }
      for (let i = undos.length - 1; i >= 0; i--) {
        try { undos[i](); } catch (e) {}
      }
      undos.length = 0;
      ['__qz_adblock_css', '__qz_adblock_site_css'].forEach((id) => {
        const s = document.getElementById(id);
        if (s) s.remove();
      });
    } catch (e) {}
    try { delete window.__qzAdblock; } catch (e) { window.__qzAdblock = undefined; }
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start);
    injectCss();
    runProcedural();
  } else {
    start();
  }
})();
"##;

// ---------------------------------------------------------------------------
// Rule engine: adblock-rust + cached filter lists.
// ---------------------------------------------------------------------------

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// Filter lists fetched and cached under the app data dir, with ordered
/// mirrors tried in turn. `easylist.to` can drop TLS mid-response on some
/// networks (surfaced by ureq as `io: unexpected end of file`), while
/// `easylist-downloads.adblockplus.org` serves the same official EasyList /
/// EasyPrivacy files. Keeping both orders covers either network.
pub const RULE_LISTS: &[(&str, &[&str])] = &[
    (
        "easylist.txt",
        &[
            "https://easylist-downloads.adblockplus.org/easylist.txt",
            "https://easylist.to/easylist/easylist.txt",
        ],
    ),
    (
        "easyprivacy.txt",
        &[
            "https://easylist-downloads.adblockplus.org/easyprivacy.txt",
            "https://easylist.to/easylist/easyprivacy.txt",
        ],
    ),
    // AdGuard Chinese filter (id 224) includes EasyList China.
    (
        "adguard-chinese.txt",
        &["https://filters.adtidy.org/extension/ublock/filters/224.txt"],
    ),
];

/// uBO scriptlet resources in the legacy template format that adblock-rust
/// can parse directly. Pinned to a tag: newer uBO splits scriptlets into ESM
/// modules that need a JS build step (see docs/adblock-verify.md).
pub const SCRIPTLET_RESOURCES: (&str, &str) = (
    "scriptlets.js",
    "https://raw.githubusercontent.com/gorhill/uBlock/1.46.0/assets/resources/scriptlets.js",
);

/// `hash` / `list_names` 仅用于 macOS 原生内容拦截规则生成；构建期的哈希与
/// 列表数量在所有平台都用于诊断日志，故非 macOS 下这两个字段无读者。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Rules {
    pub engine: adblock::Engine,
    /// Content hash of the cached lists (keys native compiled rules).
    pub hash: String,
    /// List file names that were actually loaded.
    list_names: Vec<String>,
    /// Generic (site-agnostic) CSS hide selectors, extracted verbatim from
    /// the lists. adblock-rust hands these out per DOM class/id instead, which
    /// would need a native round-trip per page; injecting the sheet once is
    /// cheaper and equivalent.
    generic_selectors: Vec<String>,
}

impl Rules {
    /// Network decision for one request. `page_url` is the top-level page URL
    /// (drives `$domain=` / third-party matching); `request_type` is an ABP
    /// style type string (`script`, `image`, `xmlhttprequest`, ...).
    pub fn should_block(&self, url: &str, page_url: &str, request_type: &str) -> bool {
        if request_type == "document" || request_type == "main_frame" {
            return false;
        }
        let source = page_url
            .parse::<url::Url>()
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .map(|_| page_url)
            .unwrap_or("");
        let Ok(req) = adblock::request::Request::new(url, source, request_type, "GET") else {
            return false;
        };
        self.engine.check_network_request(&req).should_block()
    }

    fn cosmetic_for(&self, page_url: &str) -> adblock::cosmetic_filter_cache::UrlSpecificResources {
        self.engine.url_cosmetic_resources(page_url)
    }
}

/// Network decision using the process-wide engine (Windows native path).
pub fn should_block(url: &str, page_url: &str, request_type: &str) -> bool {
    rules().should_block(url, page_url, request_type)
}

fn data_dir() -> PathBuf {
    crate::shell::app_data_dir().join("adblock")
}

static RULES: RwLock<Option<Arc<Rules>>> = RwLock::new(None);

/// The process-wide rule set: parsed from the on-disk cache at first use and
/// hot-swapped when a background download lands, so a first launch with no
/// cache starts blocking as soon as the lists arrive — no restart needed.
/// Before any list is cached this is an empty engine (the guard's seed list
/// still applies).
pub fn rules() -> Arc<Rules> {
    if let Ok(g) = RULES.read() {
        if let Some(r) = g.as_ref() {
            return r.clone();
        }
    }
    let built = Arc::new(build_rules());
    if let Ok(mut g) = RULES.write() {
        if g.is_none() {
            *g = Some(built.clone());
            return built;
        }
        return g.as_ref().unwrap().clone();
    }
    built
}

fn build_rules() -> Rules {
    {
        let dir = data_dir();
        let mut set = adblock::FilterSet::new(false);
        let mut names = Vec::new();
        let mut generic = HashSet::new();
        // Version the hash so changes in native-rule conversion invalidate
        // cached JSON / compiled WKContentRuleList identifiers.
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in b"pinea-adblock-v3" {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        for (name, _) in RULE_LISTS {
            let Ok(text) = std::fs::read_to_string(dir.join(name)) else {
                continue;
            };
            if text.trim().is_empty() {
                continue;
            }
            // FNV-1a over name + bytes: stable across runs and cheap.
            for b in name.bytes().chain(text.bytes()) {
                hash ^= b as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
            extract_generic_selectors(&text, &mut generic);
            set.add_filter_list(text, adblock::lists::ParseOptions::default());
            names.push(name.to_string());
        }
        let mut engine = adblock::Engine::new_with_filter_set(set);
        let scriptlets_path = dir.join(SCRIPTLET_RESOURCES.0);
        if let Some(resources) = load_scriptlet_resources(&scriptlets_path) {
            engine.use_resources(resources);
        }
        let mut generic_selectors: Vec<String> = generic.into_iter().collect();
        generic_selectors.sort();
        let hash = format!("{hash:016x}");
        eprintln!(
            "pinea: adblock engine ready (lists={} generic-cosmetic={} hash={})",
            names.len(),
            generic_selectors.len(),
            hash
        );
        Rules {
            engine,
            hash,
            list_names: names,
            generic_selectors,
        }
    }
}

/// Rebuild the engine from the on-disk cache and swap it in. Called after a
/// background download updates any list.
pub fn reload_rules() {
    let built = Arc::new(build_rules());
    if let Ok(mut g) = RULES.write() {
        *g = Some(built);
    }
}

fn load_scriptlet_resources(path: &Path) -> Option<Vec<adblock::resources::Resource>> {
    if !path.exists() {
        return None;
    }
    #[allow(deprecated)]
    let mut resources = adblock::resources::resource_assembler::assemble_scriptlet_resources(path);
    if resources.is_empty() {
        eprintln!("pinea: adblock scriptlet resources failed to parse (empty)");
        return None;
    }
    for res in resources.iter_mut() {
        // The legacy uBO template writes `document.currentScript === thisScript`
        // to tell its own script tag from page scripts. In an injected
        // user-script both sides are `null`, so the getter would keep
        // returning the pre-existing value instead of the constant. Guard the
        // comparison so set-constant works in the injected context too.
        if res.name == "set-constant.js" {
            use base64::Engine as _;
            let engine = base64::engine::general_purpose::STANDARD;
            if let Ok(bytes) = engine.decode(res.content.as_bytes()) {
                if let Ok(text) = String::from_utf8(bytes) {
                    let patched = text.replace(
                        "return document.currentScript === thisScript",
                        "return thisScript !== null && document.currentScript === thisScript",
                    );
                    if patched != text {
                        res.content = engine.encode(patched.as_bytes());
                    }
                }
            }
        }
    }
    eprintln!(
        "pinea: adblock scriptlet resources loaded ({})",
        resources.len()
    );
    Some(resources)
}

/// Collect generic `##selector` hide rules (no domain prefix) that are plain
/// CSS. Scriptlets (`##+js`), procedural operators and action filters
/// (`:style`, `:remove`, ...) are handled by the engine, so they are skipped
/// here; leaving them in a CSS sheet would void the whole chunk on parse.
fn extract_generic_selectors(text: &str, out: &mut HashSet<String>) {
    const SKIP: &[&str] = &[
        "+js(",
        ":has-text(",
        ":contains(",
        ":matches-",
        ":min-text-length(",
        ":upward(",
        ":xpath(",
        ":style(",
        ":remove(",
        ":remove-attr(",
        ":remove-class(",
        ":watch-attr(",
        ":nth-ancestor(",
        ":others(",
        ":if(",
        ":if-not(",
    ];
    for raw in text.lines() {
        let line = raw.trim();
        let Some(sel) = line.strip_prefix("##") else {
            continue;
        };
        if sel.is_empty() || sel.len() > 512 {
            continue;
        }
        if sel.starts_with('^') || sel.starts_with('+') || sel.contains('{') || sel.contains('}') {
            continue;
        }
        if SKIP.iter().any(|k| sel.contains(k)) {
            continue;
        }
        out.insert(sel.to_string());
    }
}

/// Download rule lists (and scriptlet resources) when the cache is missing
/// or older than 7 days. Runs on a background thread; failures keep the
/// previous cache. Completed downloads are hot-swapped into the running engine.
pub fn refresh_rules_in_background() {
    std::thread::spawn(|| {
        let dir = data_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let mut updated = false;
        for (name, urls) in RULE_LISTS {
            updated |= download_if_stale(&dir, name, urls, |text| {
                text.len() > 50_000 && text.contains("Adblock")
            });
        }
        let (name, url) = SCRIPTLET_RESOURCES;
        updated |= download_if_stale(&dir, name, &[url], |text| {
            text.len() > 5_000 && text.contains("/// ")
        });
        if updated {
            // Hot-swap: first launch (or a list update) takes effect now,
            // not at next restart. Native macOS lists recompile because
            // their cache key is the list hash.
            reload_rules();
        }
    });
}

/// Try each mirror in order until one yields a valid, complete body. Only a
/// validated response replaces the cache atomically; errors from every mirror
/// are reported together if all fail.
fn download_if_stale(
    dir: &Path,
    name: &str,
    urls: &[&str],
    valid: impl Fn(&str) -> bool,
) -> bool {
    let path = dir.join(name);
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().map(|d| d.as_secs() < 7 * 24 * 3600).unwrap_or(false))
        .unwrap_or(false);
    if fresh {
        return false;
    }
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .build()
        .new_agent();
    let mut errors = Vec::new();
    for &url in urls {
        let text = match agent.get(url).call() {
            Ok(mut resp) => match resp.body_mut().read_to_string() {
                Ok(text) => text,
                Err(e) => {
                    errors.push(format!("{url}: {e}"));
                    continue;
                }
            },
            Err(e) => {
                errors.push(format!("{url}: {e}"));
                continue;
            }
        };
        if !valid(&text) {
            errors.push(format!(
                "{url}: rejected (unexpected content, {} bytes)",
                text.len()
            ));
            continue;
        }
        let tmp = dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, &text).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
            return true;
        }
        errors.push(format!("{url}: failed to write cache"));
    }
    eprintln!(
        "pinea: adblock rule download {name} failed: {}",
        errors.join("; ")
    );
    false
}

// ---------------------------------------------------------------------------
// macOS native content blockers: convert the engine rule set to Safari
// content-blocking rules, split across lists (WebKit caps a list at 150k
// rules; each chunk repeats the ignore-previous-rules so exceptions stay
// effective within the chunk they apply to), and cache the JSON under the
// list hash so only changed lists are recompiled.
// ---------------------------------------------------------------------------

/// WebKit per-list rule limit is 150k; leave headroom.
#[cfg(target_os = "macos")]
const MAX_CB_RULES: usize = 120_000;

#[cfg(target_os = "macos")]
fn cb_dir() -> PathBuf {
    data_dir().join("cb")
}

/// Returns `(rules_hash, list_count)`. Generates and caches the chunk files
/// on first use for this list hash.
#[cfg(target_os = "macos")]
pub fn content_blocking_plan() -> (String, usize) {
    let rs = rules();
    let dir = cb_dir();
    let count_path = dir.join(format!("{}.count", rs.hash));
    if let Ok(s) = std::fs::read_to_string(&count_path) {
        if let Ok(n) = s.trim().parse::<usize>() {
            if n > 0 {
                return (rs.hash.clone(), n);
            }
        }
    }
    match generate_content_blocking_chunks(&rs, &dir) {
        Ok(n) => {
            let _ = std::fs::write(&count_path, n.to_string());
            (rs.hash.clone(), n)
        }
        Err(e) => {
            eprintln!("pinea: adblock content blocker conversion failed: {e}");
            (rs.hash.clone(), 0)
        }
    }
}

/// Cached content-blocking JSON for chunk `index` of `hash`.
#[cfg(target_os = "macos")]
pub fn content_blocking_chunk(hash: &str, index: usize) -> Option<String> {
    std::fs::read_to_string(cb_dir().join(format!("{hash}-{index}.json"))).ok()
}

#[cfg(target_os = "macos")]
fn generate_content_blocking_chunks(rs: &Rules, dir: &Path) -> Result<usize, String> {
    use adblock::content_blocking::CbType;
    if rs.list_names.is_empty() {
        return Ok(0);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("create cache dir: {e}"))?;
    let mut set = adblock::FilterSet::new(true);
    for name in &rs.list_names {
        if let Ok(text) = std::fs::read_to_string(data_dir().join(name)) {
            if !text.trim().is_empty() {
                set.add_filter_list(text, adblock::lists::ParseOptions::default());
            }
        }
    }
    let (rules, _used) = set
        .into_content_blocking()
        .map_err(|_| "content blocking requires a debug filter set".to_string())?;
    // Only network rules go into WKContentRuleList. Cosmetic rules are handled
    // in-page (guard CSS / scriptlets / procedural runtime), because the
    // content-blocking export turns unhide exceptions into broad
    // `unless-domain` css-display-none rules that hide elements on every
    // other site as well (e.g. a site exception for `#banner` hides #banner
    // everywhere else).
    let (ignores, blocks): (Vec<_>, Vec<_>) = rules
        .into_iter()
        .filter(|r| matches!(r.action.typ, CbType::Block | CbType::IgnorePreviousRules))
        .partition(|r| matches!(r.action.typ, CbType::IgnorePreviousRules));
    if blocks.is_empty() {
        return Ok(0);
    }
    let per_chunk = MAX_CB_RULES.saturating_sub(ignores.len()).max(1);
    let chunks: Vec<&[_]> = blocks.chunks(per_chunk).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        let mut rules: Vec<_> = chunk.to_vec();
        rules.extend(ignores.iter().cloned());
        let json = serde_json::to_string(&rules).map_err(|e| format!("serialize: {e}"))?;
        let path = dir.join(format!("{}-{i}.json", rs.hash));
        let tmp = dir.join(format!("{}-{i}.json.tmp", rs.hash));
        std::fs::write(&tmp, json).map_err(|e| format!("write chunk: {e}"))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("rename chunk: {e}"))?;
    }
    eprintln!(
        "pinea: adblock content blocker generated ({} block rules, {} exceptions, {} list(s))",
        blocks.len(),
        ignores.len(),
        chunks.len()
    );
    Ok(chunks.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_matching_is_suffix_aware() {
        assert!(host_blocked("doubleclick.net"));
        assert!(host_blocked("googleads.g.doubleclick.net"));
        assert!(host_blocked("WWW.Google-Analytics.com."));
        assert!(!host_blocked("notdoubleclick.net"));
        assert!(!host_blocked("example.com"));
        assert!(!host_blocked(""));
    }

    #[test]
    fn allowlist_matches_subdomains() {
        let list = vec!["example.com".to_string()];
        assert!(host_allowlisted("example.com", &list));
        assert!(host_allowlisted("www.example.com", &list));
        assert!(!host_allowlisted("badexample.com", &list));
        assert!(!host_allowlisted("other.com", &list));
    }

    #[test]
    fn guard_script_respects_toggle_and_allowlist() {
        // Guard always injects and gates in JS on the current host.
        let off = guard_script(false, "https://example.com/", &[]).unwrap();
        assert!(off.contains("if (!false || hostAllowed)"));
        assert!(off.contains("state.disable ="));
        let allowed = guard_script(true, "https://example.com/", &["example.com".into()]).unwrap();
        assert!(allowed.contains("example.com"));
        assert!(allowed.contains("state.disable ="));
        assert!(!applies(false, "https://example.com/", &[]));
        assert!(!applies(true, "https://example.com/", &["example.com".into()]));
        assert!(!applies(true, "not a url", &[]));
        assert!(applies(true, "https://news.example.org/a", &[]));
        let js = guard_script(true, "https://news.example.org/a", &[]).unwrap();
        assert!(js.contains("doubleclick.net"));
        assert!(js.contains("ins.adsbygoogle"));
        assert!(!js.contains("__PINEA_AD_HOSTS__"));
        assert!(!js.contains("__PINEA_AD_CSS__"));
        assert!(!js.contains("__PINEA_PROC_ACTIONS__"));
        assert!(!js.contains("/*__PINEA_SCRIPTLETS__*/"));
    }

    #[test]
    fn generic_selectors_skip_procedural_and_scriptlets() {
        let text = "\
##.generic-ad
##.ad-box
##+js(abort-on-property-read, foo)
##.promo:has-text(Sponsored)
example.com##.site-ad
##^script:has-text(ad)
##.styled:style(color: red)
";
        let mut out = HashSet::new();
        extract_generic_selectors(text, &mut out);
        assert!(out.contains(".generic-ad"));
        assert!(out.contains(".ad-box"));
        assert!(!out.contains(".promo:has-text(Sponsored)"));
        assert!(!out.contains(".site-ad"));
        assert!(!out.contains("^script:has-text(ad)"));
        assert!(!out.contains(".styled:style(color: red)"));
        assert_eq!(out.len(), 2);
    }

    fn sample_rules() -> Rules {
        const SAMPLE: &str = "\
||ads.example.com^
||tracker.example.net^$third-party
||restricted.example.org^$domain=foo.com
||firstparty.example.com^$~third-party
||cdn.example.com/banner/
@@||allowed.ads.example.com^
/ads[0-9]+\\.js/
##.generic-ad
example.com##.site-ad
example.com##.promo:has-text(Sponsored)
example.com##.promo2:has-text('Sponsored')
example.com##.promo3:has-text(/sponsored/i)
example.com##.promo4:upward(2)
example.com##.box:style(color: red)
example.com##+js(abort-on-property-read, __adFlag)
";
        let mut set = adblock::FilterSet::new(false);
        set.add_filter_list(SAMPLE.to_string(), adblock::lists::ParseOptions::default());
        let mut engine = adblock::Engine::new_with_filter_set(set);
        engine.use_resources(vec![adblock::resources::Resource {
            name: "abort-on-property-read.js".to_string(),
            aliases: vec![],
            kind: adblock::resources::ResourceType::Template,
            content: "Y29uc29sZS5sb2coe3sxfX0pOw==".to_string(),
            dependencies: vec![],
            permission: Default::default(),
        }]);
        Rules {
            engine,
            hash: "test".into(),
            list_names: Vec::new(),
            generic_selectors: Vec::new(),
        }
    }

    #[test]
    fn engine_honours_options_exceptions_and_regex() {
        let rs = sample_rules();
        let page = "https://news.site/article";
        // 主机规则 + 子域
        assert!(rs.should_block("https://ads.example.com/x.js", page, "script"));
        assert!(rs.should_block("https://sub.ads.example.com/x.js", page, "image"));
        // @@ 例外
        assert!(!rs.should_block("https://allowed.ads.example.com/x.js", page, "script"));
        // $third-party：跨站拦，同站放行
        assert!(rs.should_block("https://tracker.example.net/p.gif", page, "image"));
        assert!(!rs.should_block(
            "https://tracker.example.net/p.gif",
            "https://www.example.net/",
            "image"
        ));
        // $domain=foo.com：只在 foo.com 页面拦
        assert!(rs.should_block(
            "https://restricted.example.org/x.js",
            "https://foo.com/",
            "script"
        ));
        assert!(!rs.should_block(
            "https://restricted.example.org/x.js",
            "https://bar.com/",
            "script"
        ));
        // $~third-party：只拦第一方
        assert!(rs.should_block(
            "https://firstparty.example.com/x.js",
            "https://firstparty.example.com/page",
            "script"
        ));
        assert!(!rs.should_block(
            "https://firstparty.example.com/x.js",
            page,
            "script"
        ));
        // 路径片段与正则规则
        assert!(rs.should_block("https://cdn.example.com/banner/a.png", page, "image"));
        assert!(rs.should_block("https://news.site/ads12.js", page, "script"));
        // 顶层文档永不拦（避免空白页）
        assert!(!rs.should_block("https://ads.example.com/", "https://news.site/", "document"));
        // 非法 URL / 非 http(s) 不拦
        assert!(!rs.should_block("data:text/plain,x", page, "other"));
    }

    #[test]
    fn cosmetic_exposes_hide_procedural_and_scriptlet() {
        let rs = sample_rules();
        let res = rs.cosmetic_for("https://example.com/page");
        assert!(!res.generichide);
        assert!(res.hide_selectors.contains(".site-ad"));
        assert!(!res.hide_selectors.contains(".generic-ad")); // 通用类规则由 CSS 表注入
        let procs: Vec<serde_json::Value> = res
            .procedural_actions
            .iter()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert!(procs
            .iter()
            .any(|p| p["selector"].as_array().map(|a| a.iter().any(|o| o["type"] == "has-text" && o["arg"] == "Sponsored")).unwrap_or(false)));
        assert!(procs
            .iter()
            .any(|p| p["action"]["type"] == "style" && p["action"]["arg"] == "color: red"));
        assert!(res.injected_script.contains("__adFlag"));
        // 其他站点不应拿到 example.com 的隐藏规则
        let other = rs.cosmetic_for("https://other.example/page");
        assert!(!other.hide_selectors.contains(".site-ad"));
        assert!(other.procedural_actions.is_empty());
    }

}

