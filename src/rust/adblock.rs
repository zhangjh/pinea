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
    if !applies(enabled, page_url, allowlist) {
        return None;
    }
    let host = url::Url::parse(page_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default();
    let hosts_json = serde_json::to_string(BLOCKED_HOSTS).unwrap_or_else(|_| "[]".into());
    let mut selectors: Vec<String> = COSMETIC_SELECTORS.iter().map(|s| s.to_string()).collect();
    let rs = rules();
    // Generic cosmetic rules number in the thousands (EasyList ~13k); they
    // are injected as chunked CSS rules below so one invalid selector
    // cannot void the whole sheet.
    selectors.extend(rs.generic_cosmetic.iter().cloned());
    let mut h = host.to_ascii_lowercase();
    loop {
        if let Some(v) = rs.site_cosmetic.get(&h) {
            selectors.extend(v.iter().cloned());
        }
        match h.find('.') {
            Some(i) => h = h[i + 1..].to_string(),
            None => break,
        }
    }
    selectors.retain(|sel| !sel.contains('`') && !sel.contains("${") && !sel.contains("</"));
    let css = selectors
        .chunks(500)
        .map(|chunk| format!("{} {{ display: none !important; }}", chunk.join(",\n")))
        .collect::<Vec<_>>()
        .join("\n");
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
  const CSS = `__PINEA_AD_CSS__`;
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
        assert!(!applies(false, "https://example.com/", &[]));
        assert!(!applies(true, "https://example.com/", &["example.com".into()]));
        assert!(!applies(true, "not a url", &[]));
        assert!(applies(true, "https://news.example.org/a", &[]));
        let js = guard_script(true, "https://news.example.org/a", &[]).unwrap();
        assert!(js.contains("doubleclick.net"));
        assert!(js.contains("ins.adsbygoogle"));
        assert!(!js.contains("__PINEA_AD_HOSTS__"));
        assert!(!js.contains("__PINEA_AD_CSS__"));
    }
}

// ---------------------------------------------------------------------------
// Stage 2: EasyList / EasyPrivacy rule engine + native interception data.
//
// The parser intentionally implements the subset of Adblock Plus syntax that
// carries the overwhelming majority of EasyList/EasyPrivacy effect:
//   ||host^            block host and subdomains (options after $ ignored
//                      except ~third-party / domain= restrictions we cannot
//                      honour are skipped rather than over-applied)
//   @@||host^          exception: never block this host
//   ##selector         generic cosmetic hide
//   host##selector     site-specific cosmetic hide
//   /path-fragment     substring network rules containing a dot or slash
// Regex rules (/.../ ), scriptlets (##+js), and element-hiding exceptions
// (#@#) are skipped. Skipping is the safe direction: a rule we do not
// understand must not turn into a broader block than its author intended.
// ---------------------------------------------------------------------------

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

#[derive(Default, Debug)]
pub struct RuleSet {
    pub blocked_hosts: HashSet<String>,
    pub exception_hosts: HashSet<String>,
    /// Lowercase URL fragment rules as ordered segment lists (`*` and `^`
    /// in the source rule become segment boundaries); a rule matches when
    /// every segment appears in the URL in order.
    pub blocked_fragments: Vec<Vec<String>>,
    pub generic_cosmetic: Vec<String>,
    pub site_cosmetic: HashMap<String, Vec<String>>,
    pub source_lines: usize,
}

impl RuleSet {
    pub fn parse(text: &str) -> RuleSet {
        let mut rs = RuleSet::default();
        for raw in text.lines() {
            rs.source_lines += 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('!') || line.starts_with('[') {
                continue;
            }
            // Cosmetic rules.
            if let Some(idx) = line.find("##") {
                if line.contains("#@#") || line.contains("##+js") {
                    continue;
                }
                let (domains, selector) = line.split_at(idx);
                let selector = &selector[2..];
                if selector.is_empty() || selector.len() > 512 {
                    continue;
                }
                if domains.is_empty() {
                    rs.generic_cosmetic.push(selector.to_string());
                } else {
                    for d in domains.split(',') {
                        let d = d.trim().trim_start_matches('~');
                        if !d.is_empty() && !d.contains('*') {
                            rs.site_cosmetic
                                .entry(d.to_ascii_lowercase())
                                .or_default()
                                .push(selector.to_string());
                        }
                    }
                }
                continue;
            }
            if line.contains("#@#") || line.contains("#$#") || line.contains("#%#") {
                continue;
            }
            let (exception, rest) = match line.strip_prefix("@@") {
                Some(r) => (true, r),
                None => (false, line),
            };
            // Options: honour only rules without restrictions we cannot model.
            let (pattern, options) = match rest.split_once('$') {
                Some((p, o)) => (p, Some(o)),
                None => (rest, None),
            };
            if let Some(opts) = options {
                // domain= / ~third-party / first-party restrict where the rule
                // applies; applying them everywhere would over-block.
                if opts.contains("domain=")
                    || opts.contains("~third-party")
                    || opts.contains("first-party")
                    || opts.contains("document")
                    || opts.contains("elemhide")
                    || opts.contains("generichide")
                {
                    continue;
                }
            }
            if let Some(hostpart) = pattern.strip_prefix("||") {
                let host: String = hostpart
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                    .collect();
                let host = host.trim_end_matches('.').to_ascii_lowercase();
                // Only pure host rules: ||host^ or ||host/ handled as fragment
                // below when a path follows.
                let after = &hostpart[host.len()..];
                if host.contains('.') && (after.is_empty() || after.starts_with('^')) {
                    if exception {
                        rs.exception_hosts.insert(host);
                    } else {
                        rs.blocked_hosts.insert(host);
                    }
                    continue;
                }
                if !exception && host.contains('.') && after.starts_with('/') && after.len() > 1 {
                    rs.blocked_fragments.push(vec![format!(
                        "{host}{}",
                        after.to_ascii_lowercase()
                    )]);
                    continue;
                }
                continue;
            }
            // Plain fragment rules, including `*` wildcards and `^`
            // separators. Regex rules (/.../ ) stay skipped. Require enough
            // total specificity that a segment match cannot be accidental.
            if !exception && !(pattern.starts_with('/') && pattern.ends_with('/')) {
                let cleaned = pattern.trim_start_matches('|').trim_end_matches('|');
                let segments: Vec<String> = cleaned
                    .split(['*', '^'])
                    .map(|seg| seg.to_ascii_lowercase())
                    .filter(|seg| seg.len() >= 3)
                    .collect();
                let total: usize = segments.iter().map(|seg| seg.len()).sum();
                if total >= 8 && segments.iter().any(|seg| seg.len() >= 5) {
                    rs.blocked_fragments.push(segments);
                }
            }
        }
        rs
    }

    pub fn merge(&mut self, other: RuleSet) {
        self.blocked_hosts.extend(other.blocked_hosts);
        self.exception_hosts.extend(other.exception_hosts);
        self.blocked_fragments.extend(other.blocked_fragments);
        self.generic_cosmetic.extend(other.generic_cosmetic);
        for (k, v) in other.site_cosmetic {
            self.site_cosmetic.entry(k).or_default().extend(v);
        }
        self.source_lines += other.source_lines;
    }

    fn host_in(set: &HashSet<String>, host: &str) -> bool {
        let mut h = host;
        loop {
            if set.contains(h) {
                return true;
            }
            match h.find('.') {
                Some(i) => h = &h[i + 1..],
                None => return false,
            }
        }
    }

    /// Network decision for one request URL. `page_host` is the top-level
    /// page host; same-site requests are never blocked (first-party paths
    /// are the site's own, and blocking them breaks login/payment).
    pub fn should_block(&self, url: &str, page_host: &str) -> bool {
        let parsed = match url::Url::parse(url) {
            Ok(u) => u,
            Err(_) => return false,
        };
        if !matches!(parsed.scheme(), "http" | "https" | "ws" | "wss") {
            return false;
        }
        let host = match parsed.host_str() {
            Some(h) => h.to_ascii_lowercase(),
            None => return false,
        };
        let page = page_host.to_ascii_lowercase();
        if !page.is_empty() && (host == page || host.ends_with(&format!(".{page}"))) {
            return false;
        }
        if Self::host_in(&self.exception_hosts, &host) {
            return false;
        }
        if Self::host_in(&self.blocked_hosts, &host) || host_blocked(&host) {
            return true;
        }
        let lower = url.to_ascii_lowercase();
        self.blocked_fragments.iter().any(|segments| {
            let mut pos = 0usize;
            segments.iter().all(|seg| match lower[pos..].find(seg.as_str()) {
                Some(i) => {
                    pos += i + seg.len();
                    true
                }
                None => false,
            })
        })
    }

    pub fn cosmetic_for(&self, page_host: &str) -> Vec<String> {
        let mut out = self.generic_cosmetic.clone();
        let mut h = page_host.to_ascii_lowercase();
        loop {
            if let Some(v) = self.site_cosmetic.get(&h) {
                out.extend(v.iter().cloned());
            }
            match h.find('.') {
                Some(i) => h = h[i + 1..].to_string(),
                None => break,
            }
        }
        out
    }

    /// WKContentRuleList JSON for macOS native blocking. One rule per blocked
    /// host (subdomain-aware url-filter). WebKit's url-filter regex subset
    /// rejects alternation (`|` -> "Disjunctions are not supported yet"),
    /// which failed the whole list compile, so the host boundary is matched
    /// with a character class instead. Exceptions go AFTER block rules:
    /// ignore-previous-rules only cancels earlier rules in the same list.
    /// WebKit caps a list at ~150k rules; EasyList+EasyPrivacy are well under.
    pub fn content_rule_list_json(&self) -> String {
        let mut rules: Vec<serde_json::Value> = Vec::new();
        let mut hosts: Vec<&String> = self.blocked_hosts.iter().collect();
        hosts.sort();
        for host in hosts.into_iter().take(120_000) {
            rules.push(serde_json::json!({
                "trigger": {"url-filter": host_url_filter(host),
                            "resource-type": ["image","script","style-sheet","font","media","raw","svg-document","ping","websocket","other"]},
                "action": {"type": "block"}
            }));
        }
        let mut exceptions: Vec<&String> = self.exception_hosts.iter().collect();
        exceptions.sort();
        for host in exceptions.into_iter().take(20_000) {
            rules.push(serde_json::json!({
                "trigger": {"url-filter": host_url_filter(host)},
                "action": {"type": "ignore-previous-rules"}
            }));
        }
        serde_json::Value::Array(rules).to_string()
    }
}

/// url-filter for a host, matching the host itself and its subdomains.
/// Note: no `|` alternation (unsupported by WebKit content blockers); the
/// host boundary `[/:?#]` is always present because HTTP(S) URLs have at
/// least a `/` after the authority.
fn host_url_filter(host: &str) -> String {
    format!("^https?://([^/]+\\.)?{}[/:?#]", regex_escape(host))
}

fn regex_escape(s: &str) -> String {
    s.replace('.', "\\.")
}

/// Rule lists fetched and cached under the app data dir.
pub const RULE_LISTS: &[(&str, &str)] = &[
    ("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
    (
        "easyprivacy.txt",
        "https://easylist.to/easylist/easyprivacy.txt",
    ),
];

static RULES: OnceLock<RuleSet> = OnceLock::new();

/// The process-wide rule set: parsed from the on-disk cache at first use.
/// Before any download completes this is the seed list only (empty RuleSet;
/// `should_block` still consults BLOCKED_HOSTS).
pub fn rules() -> &'static RuleSet {
    RULES.get_or_init(|| {
        let dir = crate::shell::app_data_dir().join("adblock");
        let mut rs = RuleSet::default();
        for (name, _) in RULE_LISTS {
            if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
                rs.merge(RuleSet::parse(&text));
            }
        }
        rs
    })
}

/// Download rule lists when the cache is missing or older than 7 days.
/// Runs on a background thread; failures keep the previous cache. New rules
/// apply from the next app start (native lists are compiled per webview
/// config, and swapping the process-wide set mid-flight would need
/// recompilation on both platforms).
pub fn refresh_rules_in_background() {
    std::thread::spawn(|| {
        let dir = crate::shell::app_data_dir().join("adblock");
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        for (name, url) in RULE_LISTS {
            let path = dir.join(name);
            let fresh = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .map(|t| t.elapsed().map(|d| d.as_secs() < 7 * 24 * 3600).unwrap_or(false))
                .unwrap_or(false);
            if fresh {
                continue;
            }
            let agent = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(60)))
                .build()
                .new_agent();
            match agent.get(*url).call() {
                Ok(mut resp) => {
                    if let Ok(text) = resp.body_mut().read_to_string() {
                        // Sanity: a real list is hundreds of KB with the
                        // Adblock Plus header; never cache an error page.
                        if text.len() > 50_000 && text.contains("Adblock") {
                            let tmp = dir.join(format!("{name}.tmp"));
                            if std::fs::write(&tmp, &text).is_ok() {
                                let _ = std::fs::rename(&tmp, &path);
                            }
                        }
                    }
                }
                Err(e) => eprintln!("pinea: adblock rule download {name} failed: {e}"),
            }
        }
    });
}

#[cfg(test)]
mod stage2_tests {
    use super::*;

    const SAMPLE: &str = "\
! comment
[Adblock Plus 2.0]
||ads.example.com^
||tracker.example.net^$third-party
||restricted.example.org^$domain=foo.com
@@||allowed.ads.example.com^
||cdn.example.com/banner/
##.generic-ad
news.example.com##.site-ad
example.com#@#.not-this
/regex.*rule/
||firstparty.example.com^$~third-party
";

    #[test]
    fn parses_host_exception_and_cosmetic_rules() {
        let rs = RuleSet::parse(SAMPLE);
        assert!(rs.blocked_hosts.contains("ads.example.com"));
        assert!(rs.blocked_hosts.contains("tracker.example.net"));
        assert!(!rs.blocked_hosts.contains("restricted.example.org"));
        assert!(!rs.blocked_hosts.contains("firstparty.example.com"));
        assert!(rs.exception_hosts.contains("allowed.ads.example.com"));
        assert_eq!(rs.generic_cosmetic, vec![".generic-ad".to_string()]);
        assert!(rs.cosmetic_for("news.example.com").contains(&".site-ad".to_string()));
    }

    #[test]
    fn should_block_respects_exceptions_and_first_party() {
        let rs = RuleSet::parse(SAMPLE);
        assert!(rs.should_block("https://ads.example.com/x.js", "news.site"));
        assert!(rs.should_block("https://sub.ads.example.com/x.js", "news.site"));
        assert!(!rs.should_block("https://allowed.ads.example.com/x.js", "news.site"));
        assert!(!rs.should_block("https://ads.example.com/x.js", "example.com"));
        assert!(rs.should_block("https://cdn.example.com/banner/a.png", "news.site"));
        assert!(!rs.should_block("https://example.com/index.html", "news.site"));
        assert!(!rs.should_block("data:text/plain,hi", "news.site"));
    }

    #[test]
    fn content_rule_list_json_shape() {
        let rs = RuleSet::parse(SAMPLE);
        let json = rs.content_rule_list_json();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let arr = v.as_array().unwrap();
        let block_idx = arr
            .iter()
            .position(|r| {
                r["action"]["type"] == "block"
                    && r["trigger"]["url-filter"]
                        .as_str()
                        .unwrap()
                        .contains("ads\\.example\\.com")
            })
            .expect("缺少 ads.example.com 的 block 规则");
        // ignore-previous-rules 只对排在它之前的规则生效，例外必须排在拦截之后
        let exc_idx = arr
            .iter()
            .position(|r| {
                r["action"]["type"] == "ignore-previous-rules"
                    && r["trigger"]["url-filter"]
                        .as_str()
                        .unwrap()
                        .contains("allowed\\.ads\\.example\\.com")
            })
            .expect("缺少 allowed.ads.example.com 的例外规则");
        assert!(block_idx < exc_idx, "例外规则必须排在 block 规则之后");
        // WebKit 内容拦截器不支持正则 `|` 交替，出现即整表编译失败
        for r in arr {
            let f = r["trigger"]["url-filter"].as_str().unwrap();
            assert!(!f.contains('|'), "url-filter 含 WebKit 不支持的交替: {f}");
            assert!(!f.contains("\\-"), "url-filter 含多余转义: {f}");
        }
    }

    #[test]
    fn host_url_filter_matches_host_and_subdomains() {
        let f = host_url_filter("doubleclick.net");
        assert_eq!(f, "^https?://([^/]+\\.)?doubleclick\\.net[/:?#]");
        // 子域可选组 + 主机边界字符类；无 `|` 交替（WebKit 不支持）
        assert!(!f.contains('|'));
        // 真实 JSON 不含多余转义（WebKit 严格解析 `\-` 之外的转义）
        assert!(!f.contains("\\-"));
    }
}
