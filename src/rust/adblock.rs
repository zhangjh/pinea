//! Built-in ad & tracker blocking (stage 1: script-level guard + cosmetic
//! filtering). Platform-native request interception (WKContentRuleList on
//! macOS, WebView2 WebResourceRequested on Windows) and EasyList/EasyPrivacy
//! rule downloads are stage 2 — see docs/remaining-tasks.md P2.
//!
//! Stage 1 blocks, at document start:
//! - fetch / XMLHttpRequest / sendBeacon to known ad & tracker domains
//! - dynamically inserted img/iframe/script elements pointing at those domains
//! - cosmetic ad containers (CSS hide) and cookie-consent banners
//!   (auto-click "reject" when a reject button is recognisable, else hide)
//!
//! The domain/selector seed list is deliberately conservative: major ad
//! networks and analytics endpoints only, nothing that login/payment flows
//! depend on. Per-site allowlist and the global toggle live in settings.

/// Ad / tracker host suffixes blocked by the network guard.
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

/// Cosmetic selectors hidden on every page (generic ad containers).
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

/// Build the document-start guard script for a page, or `None` when blocking
/// is disabled globally or the page host is allowlisted.
pub fn guard_script(enabled: bool, page_url: &str, allowlist: &[String]) -> Option<String> {
    if !enabled {
        return None;
    }
    let host = url::Url::parse(page_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default();
    if host.is_empty() || host_allowlisted(&host, allowlist) {
        return None;
    }
    let hosts_json = serde_json::to_string(BLOCKED_HOSTS).unwrap_or_else(|_| "[]".into());
    let css = COSMETIC_SELECTORS.join(",\n");
    Some(
        GUARD_JS
            .replace("__PINEA_AD_HOSTS__", &hosts_json)
            .replace("__PINEA_AD_CSS__", &css),
    )
}

const GUARD_JS: &str = r##"
(() => {
  if (window.__qzAdblock) return;
  const HOSTS = __PINEA_AD_HOSTS__;
  const state = window.__qzAdblock = { blocked: 0 };
  const blockedHost = (h) => {
    if (!h) return false;
    h = String(h).toLowerCase().replace(/\.$/, '');
    return HOSTS.some((b) => h === b || h.endsWith('.' + b));
  };
  const blockedUrl = (u) => {
    try {
      const url = new URL(String(u), location.href);
      if (!/^https?:$/.test(url.protocol)) return false;
      // Never block same-site requests: first-party paths are the site's own.
      if (url.hostname === location.hostname) return false;
      return blockedHost(url.hostname);
    } catch (e) { return false; }
  };

  // --- network guard: fetch / XHR / beacon ---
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
      this.__qzBlocked = blockedUrl(url);
      return origOpen.apply(this, arguments);
    };
    const origSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.send = function () {
      if (this.__qzBlocked) {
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

  // --- cosmetic filtering + dynamic element guard ---
  const CSS = `__PINEA_AD_CSS__ { display: none !important; }`;
  const injectCss = () => {
    try {
      if (document.getElementById('__qz_adblock_css')) return;
      const s = document.createElement('style');
      s.id = '__qz_adblock_css';
      s.textContent = CSS;
      (document.head || document.documentElement).appendChild(s);
    } catch (e) {}
  };
  const scrub = (root) => {
    try {
      root.querySelectorAll('img[src], iframe[src], script[src]').forEach((el) => {
        const src = el.getAttribute('src') || '';
        if (src && blockedUrl(src)) {
          state.blocked += 1;
          el.removeAttribute('src');
          el.style.display = 'none';
        }
      });
    } catch (e) {}
  };

  // --- cookie-consent banners: prefer clicking "reject", else hide ---
  const REJECT_TEXT = /^(reject all|reject|decline|refuse|only necessary|necessary only|拒绝|全部拒绝|仅必要|只接受必要)$/i;
  const BANNER_SEL = '[id*="cookie" i], [class*="cookie" i], [id*="consent" i], [class*="consent" i], [id*="gdpr" i], [class*="gdpr" i]';
  const handleBanners = () => {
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
        if (!clicked) el.style.display = 'none';
      });
    } catch (e) {}
  };

  const start = () => {
    injectCss();
    scrub(document);
    handleBanners();
    try {
      const mo = new MutationObserver((muts) => {
        for (const m of muts) {
          m.addedNodes.forEach((n) => {
            if (n.nodeType === 1) scrub(n.parentElement || document);
          });
        }
        handleBanners();
      });
      mo.observe(document.documentElement, { childList: true, subtree: true });
      setTimeout(() => mo.disconnect(), 30000);
    } catch (e) {}
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start);
    injectCss();
  } else {
    start();
  }
})();
"##;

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
        assert!(guard_script(false, "https://example.com/", &[]).is_none());
        assert!(guard_script(true, "https://example.com/", &["example.com".into()]).is_none());
        let js = guard_script(true, "https://news.example.org/a", &[]).unwrap();
        assert!(js.contains("doubleclick.net"));
        assert!(js.contains("ins.adsbygoogle"));
        assert!(!js.contains("__PINEA_AD_HOSTS__"));
        assert!(!js.contains("__PINEA_AD_CSS__"));
    }
}
