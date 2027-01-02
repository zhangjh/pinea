//! wry webview construction: the shell UI webview (pinea:// assets + IPC) and
//! the per-tab page webviews (zero framework injection, only Pinea's own
//! feature scripts and callbacks).
//!
//! Every function here must run on the tao main thread (called from inside
//! `Shell::run_on_main` / the event loop setup). The returned `wry::WebView`
//! is moved into `MainState::webviews` there and only dropped there.

use super::runtime;
use super::{assets, ipc, Shell};
use crate::inject::{BRIDGE_JS, CLOSE_SHIM_JS, PAGE_AI_JS, PERM_JS, PROBE_JS};
use crate::vault::autofill::VAULT_JS;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::http::Request;
use wry::{
    NewWindowResponse, PageLoadEvent, PermissionKind, PermissionResponse, Rect, WebContext,
    WebView, WebViewBuilder,
};

/// Custom protocol scheme registered for the embedded shell assets.
pub const SHELL_SCHEME: &str = "pinea";

/// wry rewrites `pinea://localhost/...` to `http://pinea.localhost/...` on
/// Windows (WebView2 only supports custom schemes via http/https hosts);
/// macOS and Linux keep the custom scheme.
pub fn shell_url() -> String {
    format!("{SHELL_SCHEME}://localhost/index.html")
}

// Windows webviews keep wry's default WebView2 browser args (no extra
// Chromium flags): WebView2's built-in tracking prevention defaults to
// Balanced, which blocks known trackers while allowing functional
// third-party cookies. Do NOT add `--test-third-party-cookie-phaseout`
// here: that test flag blocks every third-party cookie and breaks login
// flows such as x.com ("Third-party cookie blocked in Microsoft Edge due
// to Microsoft Edge flags or browser settings").

/// Sites often sniff for an embedded WebView and serve degraded pages or
/// forced HTTP redirects (which loop forever under WebKit's HTTPS upgrades).
/// Present a normal desktop browser UA instead of the bare WebKit token.
///
/// Windows is deliberately excluded (see [`build_tab_webview`]): WebView2
/// already sends a desktop Edge UA whose version matches the runtime, and
/// Chromium computes Client Hints (`Sec-CH-UA`, `navigator.userAgentData`)
/// from the runtime, not from `with_user_agent`. Faking only the UA string
/// leaves a stale version that contradicts the Client Hints version — an
/// inconsistency risk/anti-bot engines flag as a spoofed browser. Keep the
/// engine's native UA on Windows so UA and Client Hints stay consistent.
#[cfg(not(target_os = "windows"))]
pub fn default_user_agent() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
}

/// Windows: native User-Agent + Client Hints metadata, and the override that
/// keeps WebView2 tab webviews reporting a plain Edge brand.
///
/// WebView2 advertises an extra `"Microsoft Edge WebView2"` brand in
/// `Sec-CH-UA` / `Sec-CH-UA-Full-Version-List` / `navigator.userAgentData`
/// that the Edge browser does not send. That single token marks every request
/// as coming from an embedded WebView, which anti-bot systems score (x.com
/// login risk control) and which Google's embedded-webview OAuth block keys
/// on. The shell webview (a secure `http://pinea.localhost` origin) reads the
/// runtime's own metadata once at startup and reports it over IPC; tab
/// webviews then drop that one brand token via CDP
/// `Emulation.setUserAgentOverride` — every other field (UA string, versions,
/// platform, platformVersion, architecture, bitness, model, wow64) stays
/// exactly what the engine reports, so the fingerprint stays self-consistent
/// and never goes stale across WebView2 updates. The override is native
/// (Chromium changes what it computes and serializes); nothing is injected
/// into the page.
#[cfg(target_os = "windows")]
mod ua_hints {
    use serde::{Deserialize, Serialize};
    use serde_json::{json, Value};
    use std::sync::Mutex;

    /// Brand token added by WebView2 that a normal Edge does not advertise.
    const WEBVIEW2_BRAND: &str = "Microsoft Edge WebView2";

    #[derive(Clone, Serialize, Deserialize)]
    pub struct UaBrand {
        pub brand: String,
        pub version: String,
    }

    /// Field names match `navigator.userAgentData.getHighEntropyValues()` as
    /// reported by `src/ui/app.js` (camelCase).
    #[derive(Clone, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct NativeUaHints {
        ua: String,
        brands: Vec<UaBrand>,
        full_version_list: Vec<UaBrand>,
        full_version: String,
        platform: String,
        platform_version: String,
        architecture: String,
        bitness: String,
        model: String,
        mobile: bool,
        wow64: bool,
    }

    static NATIVE: Mutex<Option<NativeUaHints>> = Mutex::new(None);

    fn has_webview2_brand(list: &[UaBrand]) -> bool {
        list.iter().any(|b| b.brand == WEBVIEW2_BRAND)
    }

    /// Store the shell's report. Ignored unless it is a complete native
    /// metadata set that actually carries the WebView2 brand we mean to drop
    /// (anything else means the runtime already omits it → no override needed).
    pub fn store(args: &Value) {
        let Ok(h) = serde_json::from_value::<NativeUaHints>(args.clone()) else {
            return;
        };
        if h.ua.is_empty()
            || h.platform.is_empty()
            || h.full_version.is_empty()
            || h.brands.is_empty()
            || h.full_version_list.is_empty()
        {
            return;
        }
        *NATIVE.lock().unwrap() = Some(h);
    }

    /// CDP params for `Emulation.setUserAgentOverride`, or `None` when the
    /// shell has not reported yet (or the native list has no WebView2 brand).
    pub fn override_params() -> Option<String> {
        let h = NATIVE.lock().unwrap().clone()?;
        if !has_webview2_brand(&h.brands) && !has_webview2_brand(&h.full_version_list) {
            return None;
        }
        let brands: Vec<&UaBrand> = h.brands.iter().filter(|b| b.brand != WEBVIEW2_BRAND).collect();
        let full: Vec<&UaBrand> = h
            .full_version_list
            .iter()
            .filter(|b| b.brand != WEBVIEW2_BRAND)
            .collect();
        Some(
            json!({
                "userAgent": h.ua,
                "userAgentMetadata": {
                    "brands": brands,
                    "fullVersionList": full,
                    "fullVersion": h.full_version,
                    "platform": h.platform,
                    "platformVersion": h.platform_version,
                    "architecture": h.architecture,
                    "model": h.model,
                    "mobile": h.mobile,
                    "bitness": h.bitness,
                    "wow64": h.wow64,
                }
            })
            .to_string(),
        )
    }
}

/// Record native UA metadata reported by the shell webview (no-op outside
/// Windows, where no override is applied).
pub fn record_native_ua_hints(args: &serde_json::Value) {
    #[cfg(target_os = "windows")]
    {
        ua_hints::store(args);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = args;
    }
}

/// Windows: apply the Client Hints override to a freshly built tab webview,
/// then start its first navigation once the override is in place (ordering is
/// guaranteed by the CDP completion callback). Falls back to a plain load —
/// engine-native hints — if the metadata was not reported yet or the CDP call
/// is rejected.
#[cfg(target_os = "windows")]
fn navigate_with_hints_override(wv: &WebView, target: &str) -> Result<(), String> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows_core::HSTRING;
    use wry::WebViewExtWindows;

    let Some(params) = ua_hints::override_params() else {
        return wv.load_url(target).map_err(|e| e.to_string());
    };
    let webview = wv.webview();
    let nav_webview = webview.clone();
    let nav_url = HSTRING::from(target);
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, _| {
        if let Err(e) = hr {
            eprintln!("pinea: setUserAgentOverride failed: {e}");
        }
        // Navigate either way: a rejected override (should not happen with a
        // complete metadata set) degrades to the engine's native hints instead
        // of leaving the tab blank.
        unsafe {
            let _ = nav_webview.Navigate(&nav_url);
        }
        Ok(())
    }));
    let method = HSTRING::from("Emulation.setUserAgentOverride");
    let params = HSTRING::from(params);
    match unsafe { webview.CallDevToolsProtocolMethod(&method, &params, &handler) } {
        Ok(()) => Ok(()),
        Err(_) => wv.load_url(target).map_err(|e| e.to_string()),
    }
}

/// Windows: suspend a warm (hidden) tab so its renderer stops running timers
/// and can trim its working set; resume before any interaction. macOS/Linux
/// have no equivalent API, so the GC skips the warm tier there entirely
/// (see `gc::WARM_FREEZE_SUPPORTED`).
#[cfg(target_os = "windows")]
pub fn set_frozen(wv: &WebView, frozen: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use webview2_com::TrySuspendCompletedHandler;
    use windows_core::Interface;
    use wry::WebViewExtWindows;

    let Ok(core) = wv.webview().cast::<ICoreWebView2_3>() else {
        eprintln!("pinea: WebView2 runtime lacks ICoreWebView2_3; warm freeze disabled");
        return;
    };
    unsafe {
        if frozen {
            let handler = TrySuspendCompletedHandler::create(Box::new(|hr, suspended| {
                if let Err(e) = hr {
                    eprintln!("pinea: TrySuspendAsync failed: {e}");
                } else if !suspended {
                    eprintln!("pinea: TrySuspendAsync declined (webview still visible)");
                }
                Ok(())
            }));
            if let Err(e) = core.TrySuspend(&handler) {
                eprintln!("pinea: TrySuspendAsync rejected: {e}");
            }
        } else if let Err(e) = core.Resume() {
            eprintln!("pinea: Resume failed: {e}");
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_frozen(_wv: &WebView, _frozen: bool) {}

/// Drop the engine's HTTP cache (disk + memory) without touching cookies,
/// localStorage or IndexedDB. Used by the cache-quota sweep
/// (`crate::cache`) once the WebView data directory passes `cache_quota_mb`;
/// deleting site data instead would sign the user out.
///
/// Windows: CDP `Network.clearBrowserCache`. The HTTP cache belongs to the
/// shared WebView2 profile, so clearing it from the shell's target drops the
/// cached responses of every tab. Returns whether the call was accepted.
/// macOS: `WKWebsiteDataStore`'s disk/memory cache types only (never
/// `WKWebsiteDataTypeCookies` / `...LocalStorage`). The removal is async, so
/// the return value means "dispatched on the main thread".
/// Linux: WebKitGTK's `WebsiteDataManager` is not exposed by wry; no-op, and
/// `cache::SUPPORTED` is false there (usage is still measured).
pub fn clear_http_cache(shell: &Shell) -> bool {
    #[cfg(target_os = "windows")]
    {
        use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
        use windows_core::HSTRING;
        use wry::WebViewExtWindows;
        shell
            .with_webview_sync("main", |wv| {
                let handler =
                    CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|hr, _| {
                        if let Err(e) = hr {
                            eprintln!("pinea: Network.clearBrowserCache failed: {e}");
                        }
                        Ok(())
                    }));
                let webview = wv.webview();
                unsafe {
                    webview
                        .CallDevToolsProtocolMethod(
                            &HSTRING::from("Network.clearBrowserCache"),
                            &HSTRING::from("{}"),
                            &handler,
                        )
                        .is_ok()
                }
            })
            .unwrap_or(false)
    }
    #[cfg(target_os = "macos")]
    {
        use block2::RcBlock;
        use objc2::rc::Retained;
        use objc2::MainThreadMarker;
        use objc2_foundation::{NSDate, NSSet, NSString};
        use objc2_web_kit::{
            WKWebsiteDataStore, WKWebsiteDataTypeDiskCache, WKWebsiteDataTypeMemoryCache,
        };
        shell
            .run_on_main_sync(|_ms| {
                let Some(mtm) = MainThreadMarker::new() else {
                    return false;
                };
                // SAFETY: the `WKWebsiteDataType*` symbols are framework
                // constants; reading them is always valid on the main thread.
                let types: Retained<NSSet<NSString>> = unsafe {
                    NSSet::from_slice(&[
                        WKWebsiteDataTypeDiskCache,
                        WKWebsiteDataTypeMemoryCache,
                    ])
                };
                let done = RcBlock::new(move || {
                    eprintln!("pinea: WebKit HTTP cache cleared");
                });
                // SAFETY: main-thread only (WKWebsiteDataStore is
                // MainThreadOnly); the default store is the one every
                // non-incognito tab uses.
                unsafe {
                    let store = WKWebsiteDataStore::defaultDataStore(mtm);
                    store.removeDataOfTypes_modifiedSince_completionHandler(
                        &types,
                        &NSDate::distantPast(),
                        &done,
                    );
                }
                true
            })
            .unwrap_or(false)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = shell;
        false
    }
}

/// Manual browser-data clear, driven by the settings "数据清理" card.
///
/// `since_secs` is a Unix-seconds lower bound (`None` = everything). Both
/// platforms clear the shared/default profile, so all tabs are affected.
/// Windows: `ICoreWebView2Profile2::ClearBrowsingData[InTimeRange]` with an
/// explicit data-kind mask (requires WebView2 1.0.1245.22+); on older runtimes
/// `ICoreWebView2Profile2` is unavailable and the call returns false.
/// macOS: `WKWebsiteDataStore.removeDataOfTypes` with matching data types and
/// `modifiedSince` (async dispatch).
/// Linux: wry 0.58 does not expose WebKitGTK's `WebsiteDataManager`; no-op.
pub fn clear_browsing_data(
    shell: &Shell,
    cache: bool,
    site_data: bool,
    since_secs: Option<f64>,
) -> bool {
    #[cfg(target_os = "windows")]
    {
        use webview2_com::{
            ClearBrowsingDataCompletedHandler,
            Microsoft::Web::WebView2::Win32::{
                COREWEBVIEW2_BROWSING_DATA_KINDS, COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE,
                COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES,
                COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
                COREWEBVIEW2_BROWSING_DATA_KINDS_SERVICE_WORKERS, ICoreWebView2Profile2,
                ICoreWebView2_13,
            },
        };
        use windows_core::Interface;
        use wry::WebViewExtWindows;

        let mut kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(0);
        if cache {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE;
        }
        if site_data {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE
                | COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES
                | COREWEBVIEW2_BROWSING_DATA_KINDS_SERVICE_WORKERS;
        }
        if kinds.0 == 0 {
            return true;
        }
        shell
            .with_webview_sync("main", move |wv| {
                let Ok(wv13) = wv.webview().cast::<ICoreWebView2_13>() else {
                    return false;
                };
                let Ok(profile) = (unsafe { wv13.Profile() }) else {
                    return false;
                };
                let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() else {
                    return false;
                };
                let handler = ClearBrowsingDataCompletedHandler::create(Box::new(|hr| {
                    if let Err(e) = hr {
                        eprintln!("pinea: ClearBrowsingData failed: {e}");
                    }
                    Ok(())
                }));
                let res = match since_secs {
                    Some(start) => {
                        let end = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs_f64() + 1.0)
                            .unwrap_or(start + 1.0);
                        unsafe {
                            profile2.ClearBrowsingDataInTimeRange(kinds, start, end.max(start + 1.0), &handler)
                        }
                    }
                    None => unsafe { profile2.ClearBrowsingData(kinds, &handler) },
                };
                res.is_ok()
            })
            .unwrap_or(false)
    }
    #[cfg(target_os = "macos")]
    {
        use block2::RcBlock;
        use objc2::rc::Retained;
        use objc2::MainThreadMarker;
        use objc2_foundation::{NSDate, NSSet, NSString};
        use objc2_web_kit::{
            WKWebsiteDataTypeCookies, WKWebsiteDataTypeDiskCache, WKWebsiteDataTypeFetchCache,
            WKWebsiteDataTypeFileSystem, WKWebsiteDataTypeIndexedDBDatabases,
            WKWebsiteDataTypeLocalStorage, WKWebsiteDataTypeMemoryCache,
            WKWebsiteDataTypeOfflineWebApplicationCache, WKWebsiteDataTypeServiceWorkerRegistrations,
            WKWebsiteDataTypeSessionStorage, WKWebsiteDataTypeWebSQLDatabases, WKWebsiteDataStore,
        };

        if !cache && !site_data {
            return true;
        }
        shell
            .run_on_main_sync(move |_ms| {
                let Some(mtm) = MainThreadMarker::new() else {
                    return false;
                };
                let mut types: Vec<&'static NSString> = Vec::new();
                // SAFETY: WebKit exports these as immutable `NSString` statics.
                if cache {
                    let cache_types = unsafe {
                        [
                            WKWebsiteDataTypeDiskCache,
                            WKWebsiteDataTypeMemoryCache,
                            WKWebsiteDataTypeFetchCache,
                            WKWebsiteDataTypeOfflineWebApplicationCache,
                        ]
                    };
                    types.extend_from_slice(&cache_types);
                }
                if site_data {
                    let site_types = unsafe {
                        [
                            WKWebsiteDataTypeCookies,
                            WKWebsiteDataTypeLocalStorage,
                            WKWebsiteDataTypeSessionStorage,
                            WKWebsiteDataTypeIndexedDBDatabases,
                            WKWebsiteDataTypeWebSQLDatabases,
                            WKWebsiteDataTypeFileSystem,
                            WKWebsiteDataTypeServiceWorkerRegistrations,
                        ]
                    };
                    types.extend_from_slice(&site_types);
                }
                let set: Retained<NSSet<NSString>> = NSSet::from_slice(&types);
                let since: Retained<NSDate> = match since_secs {
                    Some(s) => NSDate::dateWithTimeIntervalSince1970(s),
                    None => NSDate::distantPast(),
                };
                let done = RcBlock::new(move || {
                    eprintln!("pinea: WebKit browsing data cleared");
                });
                // SAFETY: main thread only; the default store backs all
                // non-incognito tabs. Incognito uses a non-persistent store.
                unsafe {
                    let store = WKWebsiteDataStore::defaultDataStore(mtm);
                    store.removeDataOfTypes_modifiedSince_completionHandler(&set, &since, &done);
                }
                true
            })
            .unwrap_or(false)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (shell, cache, site_data, since_secs);
        false
    }
}

/// Blocking form of the Client Hints override, used for Pinea-owned popups.
///
/// `NewWindowResponse::Create` starts the popup's navigation as soon as the
/// new-window request completes, so the override must be confirmed before
/// returning the webview to WebView2 — otherwise the popup's first request
/// (the OAuth URL itself) would still advertise the WebView2 brand. Bounded
/// nested message pump: WebView2 posts the CDP completion to this thread's
/// queue; on timeout the popup degrades to engine-native hints instead of
/// hanging the UI.
#[cfg(target_os = "windows")]
fn apply_hints_override_blocking(wv: &WebView) -> bool {
    use std::time::{Duration, Instant};
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows_core::HSTRING;
    use wry::WebViewExtWindows;

    let Some(params) = ua_hints::override_params() else {
        return false;
    };
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, _| {
        let _ = tx.send(hr.is_ok());
        Ok(())
    }));
    let webview = wv.webview();
    let method = HSTRING::from("Emulation.setUserAgentOverride");
    if unsafe { webview.CallDevToolsProtocolMethod(&method, &HSTRING::from(params), &handler) }
        .is_err()
    {
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Ok(ok) = rx.try_recv() {
            return ok;
        }
        if Instant::now() >= deadline {
            eprintln!("pinea: popup setUserAgentOverride timed out");
            return false;
        }
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
            };
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            unsafe {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    if let Ok(ok) = rx.try_recv() {
                        return ok;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Sized `window.open` popups (OAuth / SSO flows: Google Identity Services,
/// Apple/Microsoft login, payment dialogs).
///
/// Pinea owns these popups (`NewWindowResponse::Create`) instead of letting
/// the engine open its native popup (`Allow`): only an owned webview can be
/// given the same fingerprint treatment as tab webviews (Windows: CDP Client
/// Hints override that drops the WebView2 brand from the popup's very first
/// request; macOS: desktop Safari UA). The engine still binds the returned
/// webview as the opener's child, so `window.opener`, `postMessage` and the
/// COOP relationships behave exactly like a native popup.
///
/// Popups are not tabs: they live in a main-thread-only registry together
/// with their own tao window, are not persisted or listed, and are torn down
/// as a pair (webview before window) when the page calls `window.close()`
/// (via `pinea-bridge://popup-close`, token-checked), the user closes the
/// window, or the main window exits.
#[cfg(any(target_os = "windows", target_os = "macos"))]
mod popups {
    use super::*;
    use crate::shell::UserEvent;
    use std::cell::{Cell, RefCell};
    use tao::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
    use tao::event_loop::EventLoopWindowTarget;
    use tao::window::{Window, WindowBuilder, WindowId};

    struct PopupEntry {
        label: String,
        // Declaration order matters: the webview is dropped before its parent
        // window, so the WebView2 controller / WKWebView is torn down while
        // the HWND / NSWindow still exists.
        webview: WebView,
        window: Window,
    }

    #[derive(Default, serde::Deserialize)]
    struct PopupCloseMsg {
        #[serde(default)]
        t: String,
    }

    /// Route `pinea-bridge://popup-close` from the injected close shim: it
    /// arrives as a denied `window.open` new-window request; the navigation
    /// handler keeps the same route for WebKitGTK (Linux). Token-checked so
    /// page script cannot close a popup it does not own.
    fn route_popup_close(shell: &Shell, label: &str, token: &str, url_str: &str) {
        let Ok(u) = url::Url::parse(url_str) else {
            return;
        };
        if u.host_str() != Some("popup-close") {
            return;
        }
        let raw = u
            .query_pairs()
            .find(|(k, _)| k == "d")
            .map(|(_, v)| v.to_string())
            .unwrap_or_default();
        let msg: PopupCloseMsg = serde_json::from_str(&raw).unwrap_or_default();
        if msg.t == token {
            let s = shell.clone();
            let lbl = label.to_string();
            runtime::spawn_event(move || {
                s.run_on_main(move |_ms| close_popup(&lbl));
            });
        }
    }

    thread_local! {
        /// Event loop target, captured once at loop startup; only ever
        /// dereferenced on the main thread to build popup windows.
        static ELWT: Cell<*const EventLoopWindowTarget<UserEvent>> = Cell::new(std::ptr::null());
        static POPUPS: RefCell<Vec<PopupEntry>> = RefCell::new(Vec::new());
        static NEXT_ID: Cell<u64> = Cell::new(0);
    }

    pub fn set_event_loop_target(elwt: &EventLoopWindowTarget<UserEvent>) {
        ELWT.with(|c| c.set(elwt as *const _));
    }

    /// Create the popup window + webview and hand the webview back to wry.
    /// Falls back to the engine-native popup (`Allow`) if anything fails, so
    /// login flows never break because of the ownership attempt.
    pub fn open(
        shell: &Shell,
        url: &str,
        features: wry::NewWindowFeatures,
        incognito: bool,
    ) -> NewWindowResponse {
        let _ = url; // WebView2/WebKit navigate the returned webview themselves
        let ptr = ELWT.with(|c| c.get());
        if ptr.is_null() {
            return NewWindowResponse::Allow;
        }
        // SAFETY: wry invokes the new-window handler on the main thread
        // (Windows: posted message on the webview's message loop; macOS:
        // WKUIDelegate on the main thread) and the event loop target stays
        // valid for the whole `event_loop.run` call.
        let elwt = unsafe { &*ptr };

        let size = features.size.unwrap_or(LogicalSize::new(520.0, 640.0));
        let window = match WindowBuilder::new()
            .with_title(super::super::window::TITLE)
            .with_inner_size(size)
            .with_focused(true)
            .build(elwt)
        {
            Ok(w) => w,
            Err(e) => {
                eprintln!("pinea: popup window creation failed: {e}");
                return NewWindowResponse::Allow;
            }
        };
        crate::shell::window::apply_app_icon(&window);
        if let Some(pos) = features.position {
            // WebView2 reports the position relative to the work area and
            // WebKit relative to the screen; both are usable as-is.
            window.set_outer_position(LogicalPosition::new(pos.x, pos.y));
        } else if let Some(mon) = elwt.primary_monitor() {
            let ms = mon.size();
            let mp = mon.position();
            let ws = window.inner_size();
            window.set_outer_position(PhysicalPosition::new(
                mp.x + (ms.width as i32 - ws.width as i32) / 2,
                mp.y + (ms.height as i32 - ws.height as i32) / 2,
            ));
        }

        let id = NEXT_ID.with(|c| {
            let n = c.get() + 1;
            c.set(n);
            n
        });
        let label = format!("popup-{id}");
        let token = uuid::Uuid::new_v4().simple().to_string();
        let inner = window.inner_size();
        let scale = window.scale_factor();
        let (bw, bh) = (inner.width as f64 / scale, inner.height as f64 / scale);

        let mut builder = WebViewBuilder::new()
            .with_bounds(Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(bw, bh).into(),
            })
            .with_hotkeys_zoom(false)
            .with_incognito(incognito)
            .with_devtools(true)
            .with_initialization_script(
                crate::inject::POPUP_CLOSE_JS.replace("__PINEA_CLOSE_TOKEN__", &token),
            )
            // Popups have no page-side permission shim, so native requests are
            // always denied (OAuth flows need none of camera/mic/geolocation).
            .with_permission_handler(|_| PermissionResponse::Deny);

        #[cfg(target_os = "windows")]
        {
            use wry::WebViewBuilderExtWindows;
            builder = builder
                .with_environment(features.opener.environment.clone())
                .with_browser_accelerator_keys(false);
        }
        #[cfg(target_os = "macos")]
        {
            use wry::WebViewBuilderExtMacos;
            builder = builder
                .with_webview_configuration(features.opener.target_configuration.clone())
                .with_user_agent(default_user_agent());
        }

        // A popup may open further windows: sized ones become nested popups,
        // unsized ones join the tab strip like any page's window.open.
        let nw_shell = shell.clone();
        let nw_label = label.clone();
        let nw_token = token.clone();
        builder = builder.with_new_window_req_handler(move |url_str, features| {
            if url_str.starts_with("pinea-bridge://") {
                route_popup_close(&nw_shell, &nw_label, &nw_token, &url_str);
                return NewWindowResponse::Deny;
            }
            if features.size.is_some() {
                return open(&nw_shell, &url_str, features, incognito);
            }
            if !url_str.is_empty() {
                let s = nw_shell.clone();
                runtime::spawn_event(move || {
                    let _ = crate::browser::open_url_internal(
                        &s,
                        &url_str,
                        crate::browser::OpenOpts {
                            parent_id: None,
                            force_new: true,
                            group_id: None,
                            workspace_id: None,
                            incognito,
                            force_normal: false,
                            script_opened: true,
                        },
                    );
                });
            }
            NewWindowResponse::Deny
        });

        let nav_shell = shell.clone();
        let nav_label = label.clone();
        let nav_token = token.clone();
        builder = builder.with_navigation_handler(move |url_str: String| {
            if !url_str.starts_with("pinea-bridge://") {
                return true;
            }
            route_popup_close(&nav_shell, &nav_label, &nav_token, &url_str);
            false
        });

        let title_label = label.clone();
        builder = builder.with_document_title_changed_handler(move |title| {
            POPUPS.with(|p| {
                if let Some(e) = p.borrow().iter().find(|e| e.label == title_label) {
                    if !title.is_empty() {
                        e.window.set_title(&title);
                    }
                }
            });
        });

        let wv = match builder.build_as_child(&window) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("pinea: popup webview creation failed: {e}");
                return NewWindowResponse::Allow;
            }
        };
        crate::download_ctl::install();

        #[cfg(target_os = "windows")]
        let inner_webview = {
            use wry::WebViewExtWindows;
            apply_hints_override_blocking(&wv);
            wv.webview()
        };
        #[cfg(target_os = "macos")]
        let inner_webview = {
            use wry::WebViewExtMacOS;
            let wk: objc2::rc::Retained<objc2_web_kit::WKWebView> =
                objc2::rc::Retained::into_super(wv.webview());
            wk
        };

        POPUPS.with(|p| {
            p.borrow_mut().push(PopupEntry {
                label,
                webview: wv,
                window,
            })
        });
        NewWindowResponse::Create {
            webview: inner_webview,
        }
    }

    pub fn close_popup(label: &str) {
        let entry = POPUPS.with(|p| {
            let mut v = p.borrow_mut();
            v.iter()
                .position(|e| e.label == label)
                .map(|i| v.remove(i))
        });
        drop(entry);
    }

    pub fn close_by_window_id(window_id: WindowId) {
        let entry = POPUPS.with(|p| {
            let mut v = p.borrow_mut();
            v.iter()
                .position(|e| e.window.id() == window_id)
                .map(|i| v.remove(i))
        });
        drop(entry);
    }

    pub fn close_all() {
        let entries: Vec<PopupEntry> = POPUPS.with(|p| p.borrow_mut().drain(..).collect());
        drop(entries);
    }

    pub fn resize(window_id: WindowId) {
        POPUPS.with(|p| {
            let borrow = p.borrow();
            let Some(e) = borrow.iter().find(|e| e.window.id() == window_id) else {
                return;
            };
            let inner = e.window.inner_size();
            let scale = e.window.scale_factor();
            let rect = Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(inner.width as f64 / scale, inner.height as f64 / scale)
                    .into(),
            };
            let _ = e.webview.set_bounds(rect);
        });
    }
}

/// Record the event loop target for popup creation (no-op outside
/// Windows/macOS, where sized popups stay engine-native).
pub fn set_event_loop_target(elwt: &tao::event_loop::EventLoopWindowTarget<super::UserEvent>) {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    popups::set_event_loop_target(elwt);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = elwt;
}

pub fn close_popup_by_window(window_id: tao::window::WindowId) {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    popups::close_by_window_id(window_id);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = window_id;
}

pub fn close_all_popups() {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    popups::close_all();
}

pub fn resize_popup_window(window_id: tao::window::WindowId) {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    popups::resize(window_id);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = window_id;
}

/// User data folder handed to wry's `WebContext`: `%LOCALAPPDATA%` (Windows)
/// or `$XDG_DATA_HOME` (Linux) plus the app identifier; macOS keeps wry's
/// default data store. The WebView2 profile lives under that folder
/// (`EBWebView`), so cookies, logins and tab localStorage persist across
/// restarts.
pub fn shared_data_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)?;
        let dir = base.join(super::APP_IDENTIFIER);
        let _ = std::fs::create_dir_all(&dir);
        Some(dir)
    }
    #[cfg(target_os = "macos")]
    {
        None
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| std::path::PathBuf::from(h).join(".local").join("share"))
            })?;
        let dir = base.join(super::APP_IDENTIFIER);
        let _ = std::fs::create_dir_all(&dir);
        Some(dir)
    }
}

/// Shell UI webview: the only webview with an IPC handler. wry injects
/// `window.ipc` solely because `with_ipc_handler` is called here; tab
/// webviews never get it.
pub fn build_shell_webview(
    shell: &Shell,
    window: &tao::window::Window,
    context: &mut WebContext,
) -> Result<WebView, String> {
    let info = shell.window_info();
    let bounds = Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(info.width, info.height).into(),
    };
    let ipc_shell = shell.clone();
    #[allow(unused_mut)] // only Windows mutates the builder below
    let mut builder = WebViewBuilder::new_with_web_context(context)
        .with_url(shell_url())
        .with_custom_protocol(SHELL_SCHEME.into(), assets::handle)
        .with_initialization_script(ipc::INIT_SCRIPT)
        .with_ipc_handler(move |request: Request<String>| {
            ipc::on_message(&ipc_shell, request.body());
        })
        .with_bounds(bounds)
        .with_devtools(true)
        .with_hotkeys_zoom(false)
        .with_focused(true);

    #[cfg(target_os = "windows")]
    {
        use wry::WebViewBuilderExtWindows;
        builder = builder.with_browser_accelerator_keys(false);
    }

    builder.build_as_child(window).map_err(|e| e.to_string())
}

/// Everything the main-thread webview builder needs to know about a tab.
pub struct TabSpec {
    pub id: String,
    pub label: String,
    pub url: String,
    /// Page zoom after applying the font-size tier scale.
    pub effective_zoom: f64,
    pub incognito: bool,
    /// Per-webview token embedded in the injected KEYS_JS closure.
    pub key_token: String,
    /// Per-webview token embedded in the window.close shim (script-opened tabs only).
    pub close_token: String,
    /// True only for tabs created from a page's window.open / new-window request.
    pub script_opened: bool,
    /// Child webview bounds in logical pixels.
    pub bounds: (f64, f64, f64, f64),
    /// Adblock guard script for this page, when blocking applies.
    pub adblock_js: Option<String>,
}

/// Route one `pinea-bridge://` message from a tab webview to its Rust handler.
///
/// Injected scripts deliver these as a denied `window.open` new-window request
/// (see `inject.rs`); the navigation handler keeps the same routing for
/// WebKitGTK (Linux blocks programmatic `window.open`) and as a fallback.
fn route_tab_bridge(
    shell: &Shell,
    id: &str,
    label: &str,
    script_opened: bool,
    key_token: &str,
    close_token: &str,
    url_str: &str,
) {
    let Ok(u) = url::Url::parse(url_str) else {
        return;
    };
    match u.host_str() {
        Some("key") => {
            let s = shell.clone();
            let tok = key_token.to_string();
            runtime::spawn_event(move || crate::browser::handle_key_bridge(&s, &tok, &u));
        }
        Some("close") => {
            if script_opened {
                let s = shell.clone();
                let lbl = label.to_string();
                let tok = close_token.to_string();
                runtime::spawn_event(move || {
                    crate::browser::handle_close_bridge(&s, &lbl, &tok, &u)
                });
            }
        }
        _ => {
            let s = shell.clone();
            let id = id.to_string();
            runtime::spawn_event(move || crate::browser::handle_bridge(&s, &id, &u));
        }
    }
}

/// Tab webview: engine-clean remote page. No IPC handler (so no `window.ipc`),
/// no `__PINEA__`; only Pinea's feature scripts are injected.
pub fn build_tab_webview(
    shell: &Shell,
    window: &tao::window::Window,
    spec: TabSpec,
    context: &mut WebContext,
) -> Result<WebView, String> {
    let TabSpec {
        id,
        label,
        url,
        effective_zoom,
        incognito,
        key_token,
        close_token,
        script_opened,
        bounds,
        adblock_js,
    } = spec;
    let parsed: url::Url = url.parse().map_err(|e| format!("无效地址: {e}"))?;
    let (bx, by, bw, bh) = bounds;

    // macOS installs all tab user scripts directly on the configuration's
    // userContentController (`mac_scripts_for`) so a live settings change can
    // swap the adblock guard script without recreating the webview. Windows
    // registers the guard separately via WebView2's document-created script
    // API so it can be removed by id; the static shims stay on the builder.
    let mut builder = WebViewBuilder::new_with_web_context(context)
        .with_bounds(Rect {
            position: LogicalPosition::new(bx, by).into(),
            size: LogicalSize::new(bw, bh).into(),
        })
        .with_hotkeys_zoom(false)
        // Windows: WebView2 InPrivate mode. macOS: wry ignores this when a
        // custom configuration is supplied, so `make_mac_config` sets the
        // shared non-persistent store itself; the flag still covers the
        // fallback path where no custom configuration could be built.
        .with_incognito(incognito)
        .with_devtools(true);
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder
            .with_initialization_script(PROBE_JS)
            .with_initialization_script(PERM_JS)
            .with_initialization_script(BRIDGE_JS)
            // P1-3 页面理解：提取/定位/划词气泡；token 随每 webview 随机生成。
            .with_initialization_script(PAGE_AI_JS.replace("__PINEA_AI_TOKEN__", &key_token));
        // 无痕工作区不注入密码保险库脚本（不查询、不保存、不填充）。
        if !incognito {
            builder = builder.with_initialization_script(VAULT_JS);
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if let Some(js) = &adblock_js {
        builder = builder.with_initialization_script(js.clone());
    }

    #[cfg(not(target_os = "windows"))]
    {
        // macOS/Linux only: Windows keeps WebView2's native UA so the UA
        // version and Client Hints (`Sec-CH-UA`, `navigator.userAgentData`)
        // agree (see `default_user_agent`).
        builder = builder.with_user_agent(default_user_agent());
    }
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder
            .with_initialization_script(crate::inject::KEYS_JS.replace("__PINEA_KEY_TOKEN__", &key_token));
    }
    #[cfg(target_os = "windows")]
    {
        use wry::WebViewBuilderExtWindows;
        // Windows: hand Ctrl+F/P/R/D and friends to the page's keydown handler
        // (KEYS_JS -> bridge) instead of letting WebView2 consume them.
        builder = builder.with_browser_accelerator_keys(false);
    }
    #[cfg(not(target_os = "macos"))]
    if script_opened {
        // Only popup tabs (window.open / target=_blank) get the window.close
        // shim; ordinary tabs keep the native window.close.
        builder = builder.with_initialization_script(
            CLOSE_SHIM_JS.replace("__PINEA_CLOSE_TOKEN__", &close_token),
        );
    }

    // Page load (main frame only reaches on_page_load; subframe policy checks
    // only pass through the navigation handler).
    let pl_shell = shell.clone();
    let pl_id = id.clone();
    // Windows native adblock matches `$domain=` / third-party rules against
    // the current top-level page URL; keep it updated across navigations (the
    // initial URL goes stale as soon as the tab navigates elsewhere).
    #[cfg(target_os = "windows")]
    let win_page_url = std::sync::Arc::new(std::sync::Mutex::new(url.to_string()));
    #[cfg(target_os = "windows")]
    let pl_url = win_page_url.clone();
    #[cfg(target_os = "macos")]
    let nav_label_mac = label.clone();
    #[cfg(target_os = "macos")]
    let nav_shell_mac = shell.clone();
    builder = builder.with_on_page_load_handler(move |event, url| match event {
        PageLoadEvent::Started => {
            #[cfg(target_os = "macos")]
            adjust_mac_adblock_for_navigation(&nav_shell_mac, &nav_label_mac, &url);
            #[cfg(target_os = "windows")]
            if let Ok(mut cur) = pl_url.lock() {
                *cur = url.clone();
            }
            let s = pl_shell.clone();
            let id = pl_id.clone();
            runtime::spawn_event(move || crate::browser::on_load_started(&s, &id, &url));
        }
        PageLoadEvent::Finished => {
            let s = pl_shell.clone();
            let id = pl_id.clone();
            runtime::spawn_event(move || crate::browser::on_load_finished(&s, &id));
        }
    });

    // Navigation interception for Pinea's own bridge scheme (fallback for
    // Linux, where programmatic window.open is blocked; see `route_tab_bridge`).
    let nav_shell = shell.clone();
    let nav_id = id.clone();
    let nav_label = label.clone();
    let nav_key_token = key_token.clone();
    let nav_close_token = close_token.clone();
    builder = builder.with_navigation_handler(move |url_str: String| {
        if !url_str.starts_with("pinea-bridge://") {
            return true;
        }
        route_tab_bridge(
            &nav_shell,
            &nav_id,
            &nav_label,
            script_opened,
            &nav_key_token,
            &nav_close_token,
            &url_str,
        );
        false
    });

    let title_shell = shell.clone();
    let title_id = id.clone();
    builder = builder.with_document_title_changed_handler(move |title| {
        let s = title_shell.clone();
        let id = title_id.clone();
        runtime::spawn_event(move || crate::browser::on_title(&s, &id, &title));
    });

    let nw_shell = shell.clone();
    let nw_src = id.clone();
    let nw_label = label.clone();
    let nw_key_token = key_token.clone();
    let nw_close_token = close_token.clone();
    builder = builder.with_new_window_req_handler(move |url_str, features| {
        // Bridge messages from injected scripts: `window.open('pinea-bridge://...')`
        // is denied here and routed like a blocked navigation. This is the
        // transport for every page -> shell signal on Windows/macOS because a
        // cancelled top-level navigation still fires `beforeunload` and steals
        // keyboard focus in WebView2 (typing into login forms lost characters).
        if url_str.starts_with("pinea-bridge://") {
            route_tab_bridge(
                &nw_shell,
                &nw_src,
                &nw_label,
                script_opened,
                &nw_key_token,
                &nw_close_token,
                &url_str,
            );
            return NewWindowResponse::Deny;
        }
        // Sized popups (`window.open(url, name, "width=...,height=...")`) are
        // OAuth / SSO flows (Google Identity Services, Apple, Microsoft,
        // payment dialogs) that depend on `window.opener` + `postMessage` and
        // close themselves when finished. Routing them to a tab breaks login:
        // GSI reports "Failed to open popup window ... Maybe blocked by the
        // browser?" and its relay page renders blank. Pinea creates the popup
        // itself (`popups::open` -> `NewWindowResponse::Create`) so the popup
        // webview gets the same fingerprint setup as tabs (Windows: Client
        // Hints without the WebView2 brand; macOS: desktop Safari UA) while the
        // engine still binds it as the opener's child. Linux keeps the
        // engine-native popup (Allow): no Client Hints there, and webkit2gtk's
        // Create path needs a related-view handle Pinea does not own.
        if features.size.is_some() {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            {
                return popups::open(&nw_shell, &url_str, features, incognito);
            }
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            {
                return NewWindowResponse::Allow;
            }
        }
        if !url_str.is_empty() {
            let s = nw_shell.clone();
            let src = nw_src.clone();
            runtime::spawn_event(move || {
                let _ = crate::browser::open_url_internal(
                    &s,
                    &url_str,
                    crate::browser::OpenOpts {
                        parent_id: Some(src),
                        force_new: true,
                        group_id: None,
                        workspace_id: None,
                        incognito,
                        force_normal: false,
                        script_opened: true,
                    },
                );
            });
        }
        NewWindowResponse::Deny
    });

    // Downloads: wry passes the suggested/default path and expects it to be
    // rewritten to an absolute path (WebView2 SetResultFilePath / WKDownload
    // save URL). Returning false cancels the download.
    let dl_shell = shell.clone();
    let dl_id = id.clone();
    let dl2_shell = shell.clone();
    let dl2_id = id.clone();
    builder = builder
        .with_download_started_handler(move |url_str, path| {
            // WebView2: ResultFilePath (with server file name); WKWebView:
            // download dir + suggested filename from Content-Disposition.
            let suggested = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.to_string());
            match crate::browser::prepare_download(&dl_shell, &dl_id, &url_str, suggested.as_deref())
            {
                Some(p) => {
                    *path = p;
                    true
                }
                None => {
                    crate::download_ctl::drop_pending(&url_str);
                    false
                }
            }
        })
        .with_download_completed_handler(move |url_str, _path, success| {
            crate::browser::finish_download(&dl2_shell, &dl2_id, &url_str, success);
        });

    // Native permission callback: camera/mic/geolocation only, and only when
    // the page-level shim already got the user's approval for this document.
    let perm_shell = shell.clone();
    let perm_label = label.clone();
    builder = builder.with_permission_handler(move |kind| {
        let kind = match kind {
            PermissionKind::Camera => "camera",
            PermissionKind::Microphone => "microphone",
            PermissionKind::Geolocation => "geolocation",
            // Notifications are always denied; every other kind defaults to deny.
            _ => return PermissionResponse::Deny,
        };
        // WebKit only asks after the page-level shim got the user's answer;
        // the grant is scoped to this document and cleared on navigation.
        if crate::perm::has_grant(&perm_shell, &perm_label, kind) {
            PermissionResponse::Allow
        } else {
            PermissionResponse::Deny
        }
    });

    #[cfg(target_os = "macos")]
    let mut mac_initial_hash: Option<String> = None;
    #[cfg(target_os = "macos")]
    let mac_scripts = mac_scripts_for(&key_token, &close_token, script_opened, adblock_js.as_deref(), !incognito);
    #[cfg(target_os = "macos")]
    {
        use wry::WebViewBuilderExtMacos;
        // Only attach when blocking actually applies to the initial URL;
        // allowlisted/disabled tabs must not start with rules that would
        // block first-load subresources before the navigation adjuster runs.
        let adblock_on = crate::adblock::applies_live(parsed.as_str());
        if let Some((cfg, attached_hash)) =
            make_mac_config(incognito, adblock_on, shell, &mac_scripts)
        {
            mac_initial_hash = attached_hash;
            builder = builder.with_webview_configuration(cfg);
        } else {
            for js in &mac_scripts {
                builder = builder.with_initialization_script(js.clone());
            }
        }
    }

    // Windows starts the first navigation from `navigate_with_hints_override`
    // (after the Client Hints override lands) so even the main-document
    // request reports a plain Edge brand; other platforms navigate at build.
    #[cfg(not(target_os = "windows"))]
    {
        builder = builder.with_url(parsed.as_str());
    }

    let wv = builder.build_as_child(window).map_err(|e| e.to_string())?;
    // WebKit is loaded once a webview exists; hook WKDownload now so the tab's
    // downloads can be paused / stopped from the UI.
    crate::download_ctl::install();
    #[cfg(target_os = "macos")]
    {
        // Rule lists were attached via the configuration; record the hash so
        // sync/adjust know what this webview already carries. If compilation
        // had not finished, the completion sync attaches and records instead.
        if let Some(hash) = mac_initial_hash {
            mac_attached_mark(&label, &hash);
        }
    }
    // macOS: wrap the tab webview in a content-area container so WKInspector's
    // dock cannot resize it over Pinea's sidebar (see `wrap_in_page_container`).
    #[cfg(target_os = "macos")]
    let wv = wrap_in_page_container(wv);
    #[cfg(target_os = "windows")]
    {
        // Register the guard before the first navigation so it runs at
        // document start; it keeps an id so settings changes can replace it.
        if let Some(js) = &adblock_js {
            if let Err(e) = register_windows_guard(&wv, &label, js) {
                eprintln!("pinea: adblock guard script install failed for {label}: {e}");
            }
        }
        // Always install: the handler gates on live settings per request,
        // so allowlist/toggle changes and cross-site navigation in this
        // tab behave correctly.
        install_windows_adblock(&wv, win_page_url);
        navigate_with_hints_override(&wv, parsed.as_str())?;
    }
    let _ = wv.zoom(effective_zoom);
    Ok(wv)
}

/// macOS: give a tab webview its own clipped container inside the content
/// area. WKInspector docks by resizing the inspected WKWebView to its
/// superview, so keeping the webview in a container that matches the page area
/// means a docked inspector can never grow over Pinea's sidebar.
#[cfg(target_os = "macos")]
fn wrap_in_page_container(wv: WebView) -> WebView {
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use wry::WebViewExtMacOS;
    // SAFETY: runs on the tao main thread while the webview is live; the
    // hand-written NsRect matches NSRect on 64-bit macOS.
    unsafe {
        let obj = &*wv.webview() as *const _ as *mut objc2::runtime::AnyObject;
        if obj.is_null() {
            return wv;
        }
        let superview: *mut objc2::runtime::AnyObject = objc2::msg_send![obj, superview];
        if superview.is_null() {
            return wv;
        }
        let frame: NSRect = objc2::msg_send![obj, frame];
        let cls = objc2::class!(NSView);
        let raw: *mut objc2::runtime::AnyObject = objc2::msg_send![cls, alloc];
        if raw.is_null() {
            return wv;
        }
        let raw: *mut objc2::runtime::AnyObject = objc2::msg_send![raw, initWithFrame: frame];
        if raw.is_null() {
            return wv;
        }
        // Balance our +1; `addSubview:` keeps the container alive.
        let _container = objc2::rc::Retained::from_raw(raw);
        let _: () = objc2::msg_send![raw, setWantsLayer: true];
        let layer: *mut objc2::runtime::AnyObject = objc2::msg_send![raw, layer];
        if !layer.is_null() {
            let _: () = objc2::msg_send![layer, setMasksToBounds: true];
        }
        let _: () = objc2::msg_send![superview, addSubview: raw];
        let _: () = objc2::msg_send![obj, removeFromSuperview];
        let _: () = objc2::msg_send![raw, addSubview: obj];
        let inner = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(frame.size.width, frame.size.height),
        );
        let _: () = objc2::msg_send![obj, setFrame: inner];
    }
    wv
}

/// Position a tab webview in content-area coordinates. On macOS that means
/// moving its container (top-left origin converted to AppKit's bottom-left)
/// and keeping the webview filling it; elsewhere this is wry's `set_bounds`.
pub(crate) fn set_page_bounds_in(
    ms: &mut super::MainState,
    label: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) {
    let Some(wv) = ms.webviews.get(label) else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        use wry::WebViewExtMacOS;
        // SAFETY: called on the tao main thread with a live webview.
        unsafe {
            let obj = &*wv.webview() as *const _ as *mut objc2::runtime::AnyObject;
            if obj.is_null() {
                return;
            }
            let container: *mut objc2::runtime::AnyObject = objc2::msg_send![obj, superview];
            if container.is_null() {
                return;
            }
            let sv: *mut objc2::runtime::AnyObject = objc2::msg_send![container, superview];
            let sv_h: f64 = if sv.is_null() {
                y + h
            } else {
                let bounds: NSRect = objc2::msg_send![sv, bounds];
                bounds.size.height
            };
            let frame = NSRect::new(
                NSPoint::new(x, sv_h - y - h),
                NSSize::new(w, h),
            );
            let _: () = objc2::msg_send![container, setFrame: frame];
            let inner = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));
            let _: () = objc2::msg_send![obj, setFrame: inner];
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let rect = Rect {
            position: LogicalPosition::new(x, y).into(),
            size: LogicalSize::new(w, h).into(),
        };
        let _ = wv.set_bounds(rect);
    }
}

/// Show/hide a page webview together with its clipping container (macOS).
///
/// The container is a plain `NSView` that sits *above* the shell webview in the
/// content area. Hiding only the inner `WKWebView` leaves the empty container
/// as the hit-test target, so every pointer event over the page area is
/// swallowed instead of reaching the shell — the tab-panel overlay then gets no
/// `mousemove` (no hover highlight / close button) and only drags that started
/// outside the container keep working.
pub(crate) fn set_page_visible(wv: &WebView, visible: bool) {
    let _ = wv.set_visible(visible);
    #[cfg(target_os = "macos")]
    {
        use wry::WebViewExtMacOS;
        // SAFETY: called on the tao main thread with a live webview.
        unsafe {
            let obj = &*wv.webview() as *const _ as *mut objc2::runtime::AnyObject;
            if obj.is_null() {
                return;
            }
            let container: *mut objc2::runtime::AnyObject = objc2::msg_send![obj, superview];
            if container.is_null() {
                return;
            }
            let _: () = objc2::msg_send![container, setHidden: !visible];
        }
    }
}

/// Shared non-persistent data store for the incognito session (macOS).///
/// wry's `incognito` flag is ignored when a custom `WKWebViewConfiguration`
/// is supplied (it uses the configuration's own data store), and Pinea always
/// supplies one for `_mediaCaptureEnabled` — so the store is set here by
/// hand. One store object is shared by every incognito webview, which gives
/// Chrome's semantics: incognito tabs share one login state, cold-storing a
/// tab (destroying its webview) keeps the session, and dropping the store
/// when the session closes wipes cookies/storage. The retained pointer is
/// only ever dereferenced on the main thread (`make_mac_config` and the
/// release dispatched by `drop_incognito_store`).
#[cfg(target_os = "macos")]
static INCOGNITO_STORE: std::sync::Mutex<Option<usize>> = std::sync::Mutex::new(None);

#[cfg(target_os = "macos")]
fn incognito_store(
    mtm: objc2::MainThreadMarker,
) -> objc2::rc::Retained<objc2_web_kit::WKWebsiteDataStore> {
    use objc2::rc::Retained;
    use objc2_web_kit::WKWebsiteDataStore;
    let mut slot = INCOGNITO_STORE.lock().unwrap();
    if let Some(raw) = *slot {
        // SAFETY: pointer was retained when stored and is only used here on
        // the main thread; clone bumps the retain count for the caller.
        let store = unsafe { Retained::from_raw(raw as *mut WKWebsiteDataStore) }
            .expect("incognito store pointer");
        let cloned = store.clone();
        std::mem::forget(store);
        return cloned;
    }
    // SAFETY: main-thread only, as documented on `INCOGNITO_STORE`.
    let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
    *slot = Some(Retained::into_raw(store.clone()) as usize);
    store
}

/// macOS webview configuration (main thread only):
/// - WKWebView disables `getUserMedia` unless `_mediaCaptureEnabled` is opted
///   in (`WebKit` then asks our permission handler, which only grants what the
///   user approved in the shell prompt).
/// - Third-party cookies: each platform keeps its engine default. WKWebView's
///   ITP default blocks/partitions them (the private relax switch is never
///   called); Windows relies on WebView2's default tracking prevention
///   (Balanced: known trackers blocked, functional third-party cookies
///   allowed; no extra Chromium flags). A global third-party cookie block
///   breaks login flows (e.g. x.com).
/// - Incognito webviews get the session's shared non-persistent data store
///   (see `incognito_store`); wry would otherwise ignore its incognito flag
///   because a custom configuration is supplied.
#[cfg(target_os = "macos")]
fn make_mac_config(
    incognito: bool,
    adblock_on: bool,
    shell: &Shell,
    scripts: &[String],
) -> Option<(
    objc2::rc::Retained<objc2_web_kit::WKWebViewConfiguration>,
    Option<String>,
)> {
    use objc2::runtime::Bool;
    use objc2::MainThreadMarker;
    use objc2_web_kit::WKWebViewConfiguration;

    let mtm = MainThreadMarker::new()?;
    let cfg = unsafe { WKWebViewConfiguration::new(mtm) };
    unsafe {
        let _: () = objc2::msg_send![&*cfg, _setMediaCaptureEnabled: Bool::YES];
    }
    mac_install_user_scripts(&cfg, scripts);
    if incognito {
        // SAFETY: main-thread only; the store outlives the config via the
        // session's retained reference in `INCOGNITO_STORE`.
        unsafe { cfg.setWebsiteDataStore(&incognito_store(mtm)) };
    }
    let attached_hash = if adblock_on {
        attach_mac_adblock(&cfg, shell)
    } else {
        None
    };
    Some((cfg, attached_hash))
}

/// User scripts installed for a tab on macOS. They are all managed here (the
/// builder adds none on macOS) so a live adblock settings change can replace
/// the guard script with `removeAllUserScripts` + re-add without recreating
/// the webview.
#[cfg(target_os = "macos")]
fn mac_scripts_for(
    key_token: &str,
    close_token: &str,
    script_opened: bool,
    guard: Option<&str>,
    vault_enabled: bool,
) -> Vec<String> {
    let mut scripts = vec![
        PROBE_JS.to_string(),
        PERM_JS.to_string(),
        BRIDGE_JS.to_string(),
        PAGE_AI_JS.replace("__PINEA_AI_TOKEN__", key_token),
    ];
    if vault_enabled {
        scripts.push(VAULT_JS.to_string());
    }
    if let Some(js) = guard {
        scripts.push(js.to_string());
    }
    if script_opened {
        scripts.push(CLOSE_SHIM_JS.replace("__PINEA_CLOSE_TOKEN__", close_token));
    }
    scripts
}

/// Replace every user script on a WKUserContentController. WKUserContentController
/// has no single-script removal API, so we own the full tab script list.
#[cfg(target_os = "macos")]
fn mac_set_user_scripts(
    controller: *mut objc2::runtime::AnyObject,
    scripts: &[String],
) {
    if controller.is_null() {
        return;
    }
    unsafe {
        let _: () = objc2::msg_send![controller, removeAllUserScripts];
        let cls = objc2::class!(WKUserScript);
        for js in scripts {
            if js.is_empty() {
                continue;
            }
            let src = objc2_foundation::NSString::from_str(js);
            let alloc: *mut objc2::runtime::AnyObject = objc2::msg_send![cls, alloc];
            if alloc.is_null() {
                continue;
            }
            let script: *mut objc2::runtime::AnyObject = objc2::msg_send![
                alloc,
                initWithSource: &*src,
                injectionTime: 0isize,
                forMainFrameOnly: objc2::runtime::Bool::YES
            ];
            if script.is_null() {
                continue;
            }
            let _: () = objc2::msg_send![controller, addUserScript: script];
            let _: () = objc2::msg_send![script, release];
        }
    }
}

/// Install the initial tab user scripts on the configuration controller before
/// the WKWebView is built (so they run on the very first document).
#[cfg(target_os = "macos")]
fn mac_install_user_scripts(
    cfg: &objc2_web_kit::WKWebViewConfiguration,
    scripts: &[String],
) {
    unsafe {
        let controller: *mut objc2::runtime::AnyObject =
            objc2::msg_send![cfg, userContentController];
        mac_set_user_scripts(controller, scripts);
    }
}

/// Swap the user scripts of an existing tab webview; the new scripts apply to
/// subsequent documents in this webview.
#[cfg(target_os = "macos")]
fn mac_refresh_user_scripts(wv: &WebView, scripts: &[String]) {
    use wry::WebViewExtMacOS;
    unsafe {
        let obj = &*wv.webview() as *const _ as *mut objc2::runtime::AnyObject;
        if obj.is_null() {
            return;
        }
        let cfg: *mut objc2::runtime::AnyObject = objc2::msg_send![obj, configuration];
        if cfg.is_null() {
            return;
        }
        let controller: *mut objc2::runtime::AnyObject =
            objc2::msg_send![cfg, userContentController];
        mac_set_user_scripts(controller, scripts);
    }
}

/// Release the shared incognito store. Called when the session closes, after
/// its webviews are gone; the actual release runs on the main thread.
pub fn drop_incognito_store(shell: &Shell) {
    #[cfg(target_os = "macos")]
    {
        let raw = INCOGNITO_STORE.lock().unwrap().take();
        if let Some(raw) = raw {
            shell.run_on_main(move |_ms| {
                // SAFETY: balances the retain taken in `incognito_store`.
                unsafe {
                    drop(objc2::rc::Retained::from_raw(
                        raw as *mut objc2_web_kit::WKWebsiteDataStore,
                    ));
                }
            });
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = shell;
    }
}

/// Map a WebView2 resource context to an ABP request type. `None` means the
/// request is a top-level document, which ad blockers never block here.
#[cfg(target_os = "windows")]
fn windows_request_type(
    ctx: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
) -> Option<&'static str> {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    match ctx {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => None,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => Some("image"),
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => Some("media"),
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => Some("font"),
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => Some("script"),
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => Some("stylesheet"),
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
        | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => Some("xmlhttprequest"),
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => Some("websocket"),
        _ => Some("other"),
    }
}

/// Windows native ad blocking: WebView2 WebResourceRequested interception.
/// Every subresource request is checked against the adblock-rust engine;
/// blocked requests get an empty 403 response synthesized by the environment,
/// so ad requests never reach the network. Installed before first navigation.
#[cfg(target_os = "windows")]
fn install_windows_adblock(
    wv: &WebView,
    page_url: std::sync::Arc<std::sync::Mutex<String>>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    };
    use webview2_com::WebResourceRequestedEventHandler;
    use windows_core::{HSTRING, PCWSTR};
    use wry::WebViewExtWindows;

    let webview = wv.webview();
    let environment = wv.environment();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else { return Ok(()) };
        unsafe {
            let Ok(request) = args.Request() else {
                return Ok(());
            };
            let mut uri = windows_core::PWSTR::null();
            if request.Uri(&mut uri).is_err() || uri.is_null() {
                return Ok(());
            }
            let url = uri.to_string().unwrap_or_default();
            windows_sys::Win32::System::Com::CoTaskMemFree(uri.as_ptr() as *const _);
            let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
            if args.ResourceContext(&mut ctx).is_err() {
                return Ok(());
            }
            let Some(req_type) = windows_request_type(ctx) else {
                return Ok(());
            };
            let page = page_url.lock().map(|u| u.clone()).unwrap_or_default();
            if crate::adblock::applies_live(&page)
                && crate::adblock::should_block(&url, &page, req_type)
            {
                let no_body: Option<&windows::Win32::System::Com::IStream> = None;
                if let Ok(resp) = environment.CreateWebResourceResponse(
                    no_body,
                    403,
                    PCWSTR(HSTRING::from("Blocked by Pinea").as_ptr()),
                    PCWSTR(HSTRING::from("").as_ptr()),
                ) {
                    let _ = args.SetResponse(&resp);
                }
            }
        }
        Ok(())
    }));
    unsafe {
        let mut token: i64 = 0;
        let _ = webview.add_WebResourceRequested(&handler, &mut token);
        let _ = webview.AddWebResourceRequestedFilter(
            PCWSTR(HSTRING::from("*").as_ptr()),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        );
    }
}

/// macOS native ad blocking: adblock-rust's content-blocking export split
/// into WKContentRuleList chunks (WebKit caps a list at 150k rules), keyed by
/// the rule-list hash in WKContentRuleListStore so unchanged lists are reused
/// across launches. Compilation is async and staged: chunks are collected in
/// `MAC_BUILDING_LISTS` until every chunk succeeds, then swapped in atomically
/// so tabs keep the previous complete set meanwhile; once committed, every
/// open tab is synced (new lists attached, allowlisted tabs cleared).
#[cfg(target_os = "macos")]
static MAC_RULE_LISTS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
#[cfg(target_os = "macos")]
static MAC_RULE_COMPILE_STARTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// Hash of the complete list set in `MAC_RULE_LISTS`. Only updated when a
/// full compile succeeds, so failures keep the previous set active and allow
/// a retry on the next sync/navigation.
#[cfg(target_os = "macos")]
static MAC_COMPILED_HASH: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
/// In-flight compile target hash and chunks (owned retains; swapped/dropped
/// on the main thread only).
#[cfg(target_os = "macos")]
static MAC_BUILDING_HASH: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
#[cfg(target_os = "macos")]
static MAC_BUILDING_LISTS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
/// Labels whose webview currently has our rule lists, with the list hash
/// that was attached (a newer hash triggers remove-then-attach).
#[cfg(target_os = "macos")]
static MAC_ATTACHED: std::sync::Mutex<Vec<(String, String)>> =
    std::sync::Mutex::new(Vec::new());

/// List hash currently attached for `label`, if tracked.
#[cfg(target_os = "macos")]
fn mac_attached_hash(label: &str) -> Option<String> {
    MAC_ATTACHED
        .lock()
        .unwrap()
        .iter()
        .find(|(l, _)| l == label)
        .map(|(_, h)| h.clone())
}

/// Record `label` as carrying the rule lists for `hash`.
#[cfg(target_os = "macos")]
fn mac_attached_mark(label: &str, hash: &str) {
    let mut attached = MAC_ATTACHED.lock().unwrap();
    if let Some(entry) = attached.iter_mut().find(|(l, _)| l == label) {
        entry.1 = hash.to_string();
    } else {
        attached.push((label.to_string(), hash.to_string()));
    }
}

/// Forget `label` after its native rule lists were removed.
#[cfg(target_os = "macos")]
fn mac_attached_clear(label: &str) {
    MAC_ATTACHED.lock().unwrap().retain(|(l, _)| l != label);
}

/// Drop our retain on a compiled/attached WKContentRuleList pointer. WebKit's
/// user content controller keeps its own retain, so releasing ours here is
/// safe even while a webview still has the list attached.
#[cfg(target_os = "macos")]
fn release_rule_list(addr: usize) {
    if addr == 0 {
        return;
    }
    unsafe {
        drop(objc2::rc::Retained::from_raw(
            addr as *mut objc2::runtime::AnyObject,
        ));
    }
}

/// Complete compiled list set to attach: `(hash, list pointers)`. Triggers a
/// (re)compile when the engine hash changed, but keeps serving the previous
/// complete set until the new compile is committed. `None` when nothing has
/// been compiled yet (first launch before lists are ready).
#[cfg(target_os = "macos")]
fn mac_lists_for_attach(shell: &Shell) -> Option<(String, Vec<usize>)> {
    let current = crate::adblock::rules().hash.clone();
    let compiled = MAC_COMPILED_HASH.lock().unwrap().clone();
    if compiled != current {
        // First use, or lists were updated in the background: (re)compile.
        start_mac_rule_compile(shell);
    }
    let hash = MAC_COMPILED_HASH.lock().unwrap().clone();
    if hash.is_empty() {
        return None;
    }
    let lists: Vec<usize> = MAC_RULE_LISTS.lock().unwrap().clone();
    if lists.is_empty() {
        return None;
    }
    Some((hash, lists))
}

/// Kick off lookup/compile of every rule-list chunk. Main thread only.
#[cfg(target_os = "macos")]
fn start_mac_rule_compile(shell: &Shell) {
    use std::sync::atomic::Ordering;
    if MAC_RULE_COMPILE_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let (hash, count) = crate::adblock::content_blocking_plan();
    if count == 0 {
        // No cached lists yet (first launch): allow a retry once the
        // background download lands and a new tab/navigation asks again.
        MAC_RULE_COMPILE_STARTED.store(false, Ordering::SeqCst);
        eprintln!("pinea: adblock content blocker has no rules yet");
        return;
    }
    let stale = std::mem::take(&mut *MAC_BUILDING_LISTS.lock().unwrap());
    for addr in stale {
        release_rule_list(addr);
    }
    *MAC_BUILDING_HASH.lock().unwrap() = hash.clone();
    mac_rule_step(shell.clone(), hash, count, 0);
}

/// Abort the in-flight compile: release any chunks built so far, reset the
/// started flag (so a later sync/navigation retries), and keep the previous
/// complete list set active.
#[cfg(target_os = "macos")]
fn abort_mac_rule_compile(reason: &str) {
    use std::sync::atomic::Ordering;
    let built = std::mem::take(&mut *MAC_BUILDING_LISTS.lock().unwrap());
    for addr in built {
        release_rule_list(addr);
    }
    MAC_RULE_COMPILE_STARTED.store(false, Ordering::SeqCst);
    eprintln!("pinea: adblock content blocker compile aborted: {reason}");
}

#[cfg(target_os = "macos")]
fn mac_ns_error(err: *mut objc2::runtime::AnyObject) -> String {
    unsafe {
        if err.is_null() {
            return "unknown error".to_string();
        }
        let desc: *mut objc2::runtime::AnyObject = objc2::msg_send![err, localizedDescription];
        if desc.is_null() {
            return "unknown error".to_string();
        }
        let utf8: *const std::os::raw::c_char = objc2::msg_send![desc, UTF8String];
        if utf8.is_null() {
            return "unknown error".to_string();
        }
        std::ffi::CStr::from_ptr(utf8)
            .to_string_lossy()
            .into_owned()
    }
}

/// Look up chunk `idx` in the on-disk store; compile it from the cached JSON
/// on a miss, then move on to the next chunk. Main thread only.
#[cfg(target_os = "macos")]
fn mac_rule_step(shell: Shell, hash: String, count: usize, idx: usize) {
    if idx >= count {
        let build_hash = MAC_BUILDING_HASH.lock().unwrap().clone();
        let built = std::mem::take(&mut *MAC_BUILDING_LISTS.lock().unwrap());
        MAC_RULE_COMPILE_STARTED
            .store(false, std::sync::atomic::Ordering::SeqCst);
        if built.len() != count {
            let got = built.len();
            for addr in built {
                release_rule_list(addr);
            }
            eprintln!(
                "pinea: adblock content blocker incomplete ({got}/{count} chunk(s)); keeping previous lists"
            );
        } else {
            let old = {
                let mut lists = MAC_RULE_LISTS.lock().unwrap();
                std::mem::replace(&mut *lists, built)
            };
            *MAC_COMPILED_HASH.lock().unwrap() = build_hash.clone();
            for addr in old {
                release_rule_list(addr);
            }
            eprintln!("pinea: adblock content rule lists ready ({count}/{count})");
        }
        // Re-evaluate all open tabs: attach the committed set where blocking
        // applies (replacing stale lists), clear tabs that no longer should
        // have rules. Then catch up if the rules changed during this compile.
        mac_sync_open_tabs(&shell);
        let current = crate::adblock::rules().hash.clone();
        let compiled = MAC_COMPILED_HASH.lock().unwrap().clone();
        if compiled != current {
            start_mac_rule_compile(&shell);
        }
        return;
    }
    unsafe {
        let store_cls = objc2::class!(WKContentRuleListStore);
        let store: *mut objc2::runtime::AnyObject = objc2::msg_send![store_cls, defaultStore];
        if store.is_null() {
            abort_mac_rule_compile("WKContentRuleListStore unavailable");
            return;
        }
        let ident = objc2_foundation::NSString::from_str(&format!("pinea-adblock-v3-{hash}-{idx}"));
        let sh = shell.clone();
        let hash_cb = hash.clone();
        let handler = block2::RcBlock::new(
            move |list: *mut objc2::runtime::AnyObject,
                  _err: *mut objc2::runtime::AnyObject| {
                // Retain right here: the callback argument is released once
                // the block returns, before the queued main-thread closure runs.
                let list_addr = if list.is_null() {
                    0
                } else {
                    let kept: *mut objc2::runtime::AnyObject = objc2::msg_send![list, retain];
                    kept as usize
                };
                let sh_main = sh.clone();
                let hash_next = hash_cb.clone();
                sh.run_on_main(move |_ms| {
                    if list_addr == 0 {
                        mac_compile_step(sh_main, hash_next, count, idx);
                    } else {
                        MAC_BUILDING_LISTS.lock().unwrap().push(list_addr);
                        eprintln!("pinea: adblock content rule list {hash_next}-{idx} reused");
                        mac_rule_step(sh_main, hash_next, count, idx + 1);
                    }
                });
            },
        );
        let _: () = objc2::msg_send![
            store,
            lookUpContentRuleListForIdentifier: &*ident,
            completionHandler: &*handler
        ];
        // The store retains the handler until the lookup completes.
        std::mem::forget(handler);
    }
}

#[cfg(target_os = "macos")]
fn mac_compile_step(shell: Shell, hash: String, count: usize, idx: usize) {
    let Some(json) = crate::adblock::content_blocking_chunk(&hash, idx) else {
        abort_mac_rule_compile(&format!("chunk missing ({hash}-{idx})"));
        return;
    };
    let json_len = json.len();
    unsafe {
        // `defaultStore` is autoreleased: re-fetch it here instead of keeping
        // the pointer across the async callback.
        let store_cls = objc2::class!(WKContentRuleListStore);
        let store: *mut objc2::runtime::AnyObject = objc2::msg_send![store_cls, defaultStore];
        if store.is_null() {
            abort_mac_rule_compile("WKContentRuleListStore unavailable");
            return;
        }
        let ident = objc2_foundation::NSString::from_str(&format!("pinea-adblock-v3-{hash}-{idx}"));
        let encoded = objc2_foundation::NSString::from_str(&json);
        let sh = shell.clone();
        let hash_cb = hash.clone();
        let handler = block2::RcBlock::new(
            move |list: *mut objc2::runtime::AnyObject,
                  err: *mut objc2::runtime::AnyObject| {
                // Retain the compiled list immediately: it is released once
                // the block returns, before our queued main-thread closure.
                let (list_addr, err_msg) = if list.is_null() {
                    (0usize, Some(mac_ns_error(err)))
                } else {
                    let kept: *mut objc2::runtime::AnyObject = objc2::msg_send![list, retain];
                    (kept as usize, None)
                };
                let sh_main = sh.clone();
                let hash_next = hash_cb.clone();
                sh.run_on_main(move |_ms| {
                    if list_addr != 0 {
                        MAC_BUILDING_LISTS.lock().unwrap().push(list_addr);
                        eprintln!(
                            "pinea: adblock content rule list {hash_next}-{idx} compiled ({json_len} bytes)"
                        );
                        mac_rule_step(sh_main, hash_next, count, idx + 1);
                    } else {
                        // 编译失败时整块规则不生效，必须把原因打出来便于定位；
                        // 中止整批（保留旧完整列表），下次导航/同步会重试。
                        let reason = err_msg.unwrap_or_else(|| "unknown error".to_string());
                        eprintln!(
                            "pinea: adblock content rule list {hash_next}-{idx} compile failed: {reason}"
                        );
                        abort_mac_rule_compile(&format!("compile failed ({hash_next}-{idx})"));
                    }
                });
            },
        );
        let _: () = objc2::msg_send![
            store,
            compileContentRuleListForIdentifier: &*ident,
            encodedContentRuleList: &*encoded,
            completionHandler: &*handler
        ];
        std::mem::forget(handler);
    }
}

/// Bring `wv` in line with whether blocking should apply to its current page:
/// remove stale/undesired rule lists, and attach the current complete set
/// (after `removeAllContentRuleLists`, so a rules update never stacks old and
/// new chunks). Main thread only.
#[cfg(target_os = "macos")]
fn mac_sync_tab(shell: &Shell, wv: &WebView, label: &str, want: bool) {
    let attached = mac_attached_hash(label);
    if !want {
        if attached.is_some() {
            remove_rule_lists_from_webview(wv);
            mac_attached_clear(label);
        }
        return;
    }
    let Some((hash, lists)) = mac_lists_for_attach(shell) else {
        return;
    };
    if attached.as_deref() == Some(hash.as_str()) {
        return;
    }
    remove_rule_lists_from_webview(wv);
    attach_rule_lists_to_webview(wv, &lists);
    mac_attached_mark(label, &hash);
}

/// Re-evaluate native rule lists for every open tab. Queued onto the main
/// thread so callers (settings updates, compile completion) need not be on it.
#[cfg(target_os = "macos")]
fn mac_sync_open_tabs(shell: &Shell) {
    let sh = shell.clone();
    shell.run_on_main(move |ms| {
        let targets: Vec<(String, String)> = {
            let st = sh.state();
            let core = st.0.lock().unwrap();
            core.label_map
                .iter()
                .filter_map(|(label, id)| {
                    let rt = core.tabs.get(id)?;
                    Some((label.clone(), rt.current_url.clone()))
                })
                .collect()
        };
        for (label, url) in targets {
            if let Some(wv) = ms.webviews.get(&label) {
                mac_sync_tab(&sh, wv, &label, crate::adblock::applies_live(&url));
            }
        }
    });
}

/// Public hook for settings changes (toggle / allowlist): macOS native rule
/// lists are snapshots, so already-open tabs must be synced explicitly.
#[cfg(target_os = "macos")]
pub fn sync_mac_adblock_tabs(shell: &Shell) {
    mac_sync_open_tabs(shell);
}

/// Attach compiled rule lists (when a complete set is ready) to a tab
/// configuration; returns the attached list hash for tracking. Main thread
/// only.
#[cfg(target_os = "macos")]
fn attach_mac_adblock(
    cfg: &objc2_web_kit::WKWebViewConfiguration,
    shell: &Shell,
) -> Option<String> {
    let (hash, lists) = mac_lists_for_attach(shell)?;
    unsafe {
        let controller: *mut objc2::runtime::AnyObject =
            objc2::msg_send![cfg, userContentController];
        if !controller.is_null() {
            for list in lists {
                let _: () = objc2::msg_send![
                    controller,
                    addContentRuleList: list as *mut objc2::runtime::AnyObject
                ];
            }
        }
    }
    Some(hash)
}

/// Add compiled rule lists to an already-created tab webview. Main thread only.
#[cfg(target_os = "macos")]
fn attach_rule_lists_to_webview(wv: &WebView, lists: &[usize]) {
    use wry::WebViewExtMacOS;
    unsafe {
        let view = wv.webview();
        let obj = &*view as *const _ as *mut objc2::runtime::AnyObject;
        if obj.is_null() {
            return;
        }
        let cfg: *mut objc2::runtime::AnyObject = objc2::msg_send![obj, configuration];
        if cfg.is_null() {
            return;
        }
        let controller: *mut objc2::runtime::AnyObject =
            objc2::msg_send![cfg, userContentController];
        if controller.is_null() {
            return;
        }
        for list in lists {
            let _: () =
                objc2::msg_send![controller, addContentRuleList: *list as *mut objc2::runtime::AnyObject];
        }
    }
}

/// Remove every content rule list from a tab webview's user content
/// controller. Main thread only.
#[cfg(target_os = "macos")]
fn remove_rule_lists_from_webview(wv: &WebView) {
    use wry::WebViewExtMacOS;
    unsafe {
        let view = wv.webview();
        let obj = &*view as *const _ as *mut objc2::runtime::AnyObject;
        if obj.is_null() {
            return;
        }
        let cfg: *mut objc2::runtime::AnyObject = objc2::msg_send![obj, configuration];
        if cfg.is_null() {
            return;
        }
        let controller: *mut objc2::runtime::AnyObject =
            objc2::msg_send![cfg, userContentController];
        if !controller.is_null() {
            let _: () = objc2::msg_send![controller, removeAllContentRuleLists];
        }
    }
}

/// macOS: keep native rule lists in sync with the tab's current site.
/// Navigating to an allowlisted site (or toggling blocking off) removes
/// them; navigating back re-attaches. Main thread queue.
#[cfg(target_os = "macos")]
fn adjust_mac_adblock_for_navigation(shell: &Shell, label: &str, url: &str) {
    let label = label.to_string();
    let url = url.to_string();
    let sh = shell.clone();
    shell.run_on_main(move |ms| {
        let Some(wv) = ms.webviews.get(&label) else {
            return;
        };
        let want = crate::adblock::applies_live(&url);
        mac_sync_tab(&sh, wv, &label, want);
    });
}

// ---------------------------------------------------------------------------
// Live adblock settings: update open tabs' guard scripts in place
// ---------------------------------------------------------------------------

/// Windows: WebView2 script id of each tab's adblock guard, keyed by label.
/// The guard is registered/removed separately from the static builder shims
/// so settings changes can swap it by id.
#[cfg(target_os = "windows")]
static WIN_GUARD_SCRIPTS: std::sync::Mutex<Vec<(String, String)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(target_os = "windows")]
fn remember_windows_guard(label: &str, id: &str) {
    let mut g = WIN_GUARD_SCRIPTS.lock().unwrap();
    if let Some(entry) = g.iter_mut().find(|(l, _)| l == label) {
        entry.1 = id.to_string();
    } else {
        g.push((label.to_string(), id.to_string()));
    }
}

#[cfg(target_os = "windows")]
fn take_windows_guard(label: &str) -> Option<String> {
    let mut g = WIN_GUARD_SCRIPTS.lock().unwrap();
    let pos = g.iter().position(|(l, _)| l == label)?;
    Some(g.remove(pos).1)
}

/// Drop the guard-script id record when a tab webview is destroyed.
#[cfg(target_os = "windows")]
pub(crate) fn forget_windows_guard(label: &str) {
    WIN_GUARD_SCRIPTS.lock().unwrap().retain(|(l, _)| l != label);
}

/// Register the tab's guard as a WebView2 document-created script and wait
/// for its id, so it is active before the first navigation and can be removed
/// by id on a later settings change.
#[cfg(target_os = "windows")]
fn register_windows_guard(wv: &WebView, label: &str, js: &str) -> Result<(), String> {
    use webview2_com::AddScriptToExecuteOnDocumentCreatedCompletedHandler;
    use windows_core::{HSTRING, PCWSTR};
    use wry::WebViewExtWindows;
    let webview = wv.webview();
    let h = HSTRING::from(js);
    let lbl = label.to_string();
    let result = AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            webview
                .AddScriptToExecuteOnDocumentCreated(PCWSTR(h.as_ptr()), &handler)
                .map_err(Into::into)
        }),
        Box::new(
            move |res: windows::core::Result<()>, id: String| {
                res?;
                if !id.is_empty() {
                    remember_windows_guard(&lbl, &id);
                }
                Ok(())
            },
        ),
    );
    result.map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
fn remove_windows_guard(wv: &WebView, label: &str) {
    let Some(id) = take_windows_guard(label) else {
        return;
    };
    use windows_core::{HSTRING, PCWSTR};
    use wry::WebViewExtWindows;
    let webview = wv.webview();
    let h = HSTRING::from(id);
    unsafe {
        if let Err(e) = webview.RemoveScriptToExecuteOnDocumentCreated(PCWSTR(h.as_ptr())) {
            eprintln!("pinea: adblock guard script remove failed for {label}: {e}");
        }
    }
}

/// Apply an adblock settings change to every open tab:
/// 1. Re-inject the guard with the new settings snapshot for future documents
///    (the allowlist/switch applies across navigations in existing tabs).
/// 2. If blocking applicability changed for the tab's current page, update the
///    loaded document in place: evaluate the fresh guard when it turned on, or
///    call the guard's own `disable()` cleanup when it turned off (restores
///    hidden elements/removed nodes and stops observers without a reload, so
///    form input and active calls survive).
pub fn refresh_adblock_tabs(
    shell: &Shell,
    prev_enabled: bool,
    prev_allowlist: &[String],
    enabled: bool,
    allowlist: &[String],
) {
    if prev_enabled == enabled && prev_allowlist == allowlist {
        return;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (
            shell,
            prev_enabled,
            prev_allowlist,
            enabled,
            allowlist,
        );
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let sh = shell.clone();
        let prev_allow = prev_allowlist.to_vec();
        let allow = allowlist.to_vec();
        shell.run_on_main(move |ms| {
            let entries: Vec<(String, String)> = {
                let st = sh.state();
                let core = st.0.lock().unwrap();
                core.label_map
                    .iter()
                    .map(|(label, id)| (label.clone(), id.clone()))
                    .collect()
            };
            for (label, tab_id) in entries {
                let Some(wv) = ms.webviews.get(&label) else {
                    continue;
                };
                #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
                let (url, script_opened, key_token, close_token, incognito) = {
                    let st = sh.state();
                    let core = st.0.lock().unwrap();
                    match core.tabs.get(&tab_id) {
                        Some(rt) => (
                            rt.current_url.clone(),
                            rt.script_opened,
                            rt.key_token.clone(),
                            rt.close_token.clone(),
                            rt.incognito,
                        ),
                        None => continue,
                    }
                };
                let prev_applies = crate::adblock::applies(prev_enabled, &url, &prev_allow);
                let now_applies = crate::adblock::applies(enabled, &url, &allow);
                let guard = crate::adblock::guard_script(enabled, &url, &allow);
                #[cfg(target_os = "macos")]
                {
                    let scripts = mac_scripts_for(
                        key_token.as_deref().unwrap_or(""),
                        close_token.as_deref().unwrap_or(""),
                        script_opened,
                        guard.as_deref(),
                        !incognito,
                    );
                    mac_refresh_user_scripts(wv, &scripts);
                }
                #[cfg(target_os = "windows")]
                {
                    remove_windows_guard(wv, &label);
                    if let Some(js) = &guard {
                        if let Err(e) = register_windows_guard(wv, &label, js) {
                            eprintln!(
                                "pinea: adblock guard script refresh failed for {label}: {e}"
                            );
                        }
                    }
                }
                if prev_applies != now_applies {
                    if now_applies {
                        if let Some(js) = guard {
                            // Re-run the fresh guard in the current document:
                            // the page previously had no active guard (or its
                            // disable() removed window.__qzAdblock), so the
                            // IIFE installs itself and filters in place.
                            let _ = wv.evaluate_script(&js);
                        }
                    } else {
                        let _ = wv.evaluate_script(
                            "(function(){var q=window.__qzAdblock;if(q&&typeof q.disable==='function')q.disable();})();",
                        );
                    }
                }
            }
        });
    }
}
