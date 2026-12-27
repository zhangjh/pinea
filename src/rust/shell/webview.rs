//! wry webview construction: the shell UI webview (pinea:// assets + IPC) and
//! the per-tab page webviews (zero framework injection, only Pinea's own
//! feature scripts and callbacks).
//!
//! Every function here must run on the tao main thread (called from inside
//! `Shell::run_on_main` / the event loop setup). The returned `wry::WebView`
//! is moved into `MainState::webviews` there and only dropped there.

use super::runtime;
use super::{assets, ipc, Shell};
use crate::inject::{BRIDGE_JS, CLOSE_SHIM_JS, PERM_JS, PROBE_JS};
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
        builder = builder.with_new_window_req_handler(move |url_str, features| {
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
            if let Ok(u) = url::Url::parse(&url_str) {
                if u.host_str() == Some("popup-close") {
                    let raw = u
                        .query_pairs()
                        .find(|(k, _)| k == "d")
                        .map(|(_, v)| v.to_string())
                        .unwrap_or_default();
                    let msg: PopupCloseMsg = serde_json::from_str(&raw).unwrap_or_default();
                    if msg.t == nav_token {
                        let s = nav_shell.clone();
                        let lbl = nav_label.clone();
                        runtime::spawn_event(move || {
                            s.run_on_main(move |_ms| close_popup(&lbl));
                        });
                    }
                }
            }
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

    let mut builder = WebViewBuilder::new_with_web_context(context)
        .with_bounds(Rect {
            position: LogicalPosition::new(bx, by).into(),
            size: LogicalSize::new(bw, bh).into(),
        })
        .with_initialization_script(PROBE_JS)
        .with_initialization_script(PERM_JS)
        .with_initialization_script(BRIDGE_JS)
        .with_hotkeys_zoom(false)
        // Windows: WebView2 InPrivate mode. macOS: wry ignores this when a
        // custom configuration is supplied, so `make_mac_config` sets the
        // shared non-persistent store itself; the flag still covers the
        // fallback path where no custom configuration could be built.
        .with_incognito(incognito)
        .with_devtools(true);
    let _adblock_on = adblock_js.is_some();
    if let Some(js) = adblock_js {
        builder = builder.with_initialization_script(js);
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

    // Navigation interception for Pinea's own bridge scheme.
    let nav_shell = shell.clone();
    let nav_id = id.clone();
    let nav_label = label.clone();
    let nav_key_token = key_token.clone();
    let nav_close_token = close_token.clone();
    builder = builder.with_navigation_handler(move |url_str: String| {
        if !url_str.starts_with("pinea-bridge://") {
            return true;
        }
        if let Ok(u) = url::Url::parse(&url_str) {
            match u.host_str() {
                Some("key") => {
                    let s = nav_shell.clone();
                    let tok = nav_key_token.clone();
                    runtime::spawn_event(move || crate::browser::handle_key_bridge(&s, &tok, &u));
                }
                Some("close") => {
                    if script_opened {
                        let s = nav_shell.clone();
                        let lbl = nav_label.clone();
                        let tok = nav_close_token.clone();
                        runtime::spawn_event(move || {
                            crate::browser::handle_close_bridge(&s, &lbl, &tok, &u)
                        });
                    }
                }
                _ => {
                    let s = nav_shell.clone();
                    let id = nav_id.clone();
                    runtime::spawn_event(move || crate::browser::handle_bridge(&s, &id, &u));
                }
            }
        }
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
    builder = builder.with_new_window_req_handler(move |url_str, features| {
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
                None => false,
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
    {
        use wry::WebViewBuilderExtMacos;
        if let Some(cfg) = make_mac_config(incognito, true, shell) {
            builder = builder.with_webview_configuration(cfg);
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
    #[cfg(target_os = "macos")]
    {
        // Rule lists were attached via the configuration; record it so the
        // navigation adjuster does not attach them twice. If compilation
        // had not finished, retrofit attaches and records instead.
        if !MAC_RULE_LISTS.lock().unwrap().is_empty() {
            mac_attached_mark(&label);
        }
    }
    // macOS: wrap the tab webview in a content-area container so WKInspector's
    // dock cannot resize it over Pinea's sidebar (see `wrap_in_page_container`).
    #[cfg(target_os = "macos")]
    let wv = wrap_in_page_container(wv);
    #[cfg(target_os = "windows")]
    {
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
) -> Option<objc2::rc::Retained<objc2_web_kit::WKWebViewConfiguration>> {
    use objc2::runtime::Bool;
    use objc2::MainThreadMarker;
    use objc2_web_kit::WKWebViewConfiguration;

    let mtm = MainThreadMarker::new()?;
    let cfg = unsafe { WKWebViewConfiguration::new(mtm) };
    unsafe {
        let _: () = objc2::msg_send![&*cfg, _setMediaCaptureEnabled: Bool::YES];
    }
    if incognito {
        // SAFETY: main-thread only; the store outlives the config via the
        // session's retained reference in `INCOGNITO_STORE`.
        unsafe { cfg.setWebsiteDataStore(&incognito_store(mtm)) };
    }
    if adblock_on {
        attach_mac_adblock(&cfg, shell);
    }
    Some(cfg)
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
/// across launches. Compilation is async; tabs created before it finishes
/// (startup restore or the first tab) are retrofitted with all chunks once
/// ready, so every open tab gets native blocking.
#[cfg(target_os = "macos")]
static MAC_RULE_LISTS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
#[cfg(target_os = "macos")]
static MAC_RULE_COMPILE_STARTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// Hash of the lists currently compiled/attached; a background list
/// download changes the engine hash and triggers recompilation.
#[cfg(target_os = "macos")]
static MAC_COMPILED_HASH: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
/// Labels whose webview currently has the rule lists attached.
#[cfg(target_os = "macos")]
static MAC_ATTACHED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Record `label` as having the native rule lists attached (dedup, const-free
/// because `HashSet::new` is not usable in a static initializer).
#[cfg(target_os = "macos")]
fn mac_attached_mark(label: &str) {
    let mut attached = MAC_ATTACHED.lock().unwrap();
    if !attached.iter().any(|l| l == label) {
        attached.push(label.to_string());
    }
}

/// Forget `label` after its native rule lists were removed.
#[cfg(target_os = "macos")]
fn mac_attached_clear(label: &str) {
    MAC_ATTACHED.lock().unwrap().retain(|l| l != label);
}

#[cfg(target_os = "macos")]
fn mac_rule_lists(shell: &Shell) -> Vec<*mut objc2::runtime::AnyObject> {
    let current = crate::adblock::rules().hash.clone();
    let compiled = MAC_COMPILED_HASH.lock().unwrap().clone();
    if compiled != current {
        // First use, or lists were updated in the background: (re)compile.
        start_mac_rule_compile(shell);
        if compiled.is_empty() {
            return Vec::new();
        }
        // Keep serving the previous lists until the new ones are ready.
    }
    MAC_RULE_LISTS
        .lock()
        .unwrap()
        .iter()
        .map(|p| *p as *mut objc2::runtime::AnyObject)
        .collect()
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
    *MAC_COMPILED_HASH.lock().unwrap() = hash.clone();
    MAC_RULE_LISTS.lock().unwrap().clear();
    MAC_ATTACHED.lock().unwrap().clear();
    mac_rule_step(shell.clone(), hash, count, 0);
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
        MAC_RULE_COMPILE_STARTED
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let ready = MAC_RULE_LISTS.lock().unwrap().len();
        eprintln!("pinea: adblock content rule lists ready ({ready}/{count})");
        retrofit_mac_rule_lists(&shell);
        return;
    }
    unsafe {
        let store_cls = objc2::class!(WKContentRuleListStore);
        let store: *mut objc2::runtime::AnyObject = objc2::msg_send![store_cls, defaultStore];
        if store.is_null() {
            eprintln!("pinea: adblock WKContentRuleListStore unavailable");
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
                        MAC_RULE_LISTS.lock().unwrap().push(list_addr);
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
        eprintln!("pinea: adblock content blocker chunk missing ({hash}-{idx})");
        mac_rule_step(shell, hash, count, idx + 1);
        return;
    };
    let json_len = json.len();
    unsafe {
        // `defaultStore` is autoreleased: re-fetch it here instead of keeping
        // the pointer across the async callback.
        let store_cls = objc2::class!(WKContentRuleListStore);
        let store: *mut objc2::runtime::AnyObject = objc2::msg_send![store_cls, defaultStore];
        if store.is_null() {
            eprintln!("pinea: adblock WKContentRuleListStore unavailable");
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
                        MAC_RULE_LISTS.lock().unwrap().push(list_addr);
                        eprintln!(
                            "pinea: adblock content rule list {hash_next}-{idx} compiled ({json_len} bytes)"
                        );
                    } else {
                        // 编译失败时整块规则不生效，必须把原因打出来便于定位。
                        eprintln!(
                            "pinea: adblock content rule list {hash_next}-{idx} compile failed: {}",
                            err_msg.unwrap_or_else(|| "unknown error".to_string())
                        );
                    }
                    mac_rule_step(sh_main, hash_next, count, idx + 1);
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

/// Attach all compiled rule lists to tabs that opened before compilation
/// finished (startup restore, the first tab). Main thread only.
#[cfg(target_os = "macos")]
fn retrofit_mac_rule_lists(shell: &Shell) {
    let sh = shell.clone();
    shell.run_on_main(move |ms| {
        let lists: Vec<usize> = MAC_RULE_LISTS.lock().unwrap().clone();
        if lists.is_empty() {
            return;
        }
        let targets: Vec<String> = {
            let st = sh.state();
            let core = st.0.lock().unwrap();
            core.label_map
                .iter()
                .filter_map(|(label, id)| {
                    let rt = core.tabs.get(id)?;
                    crate::adblock::applies_live(&rt.current_url).then(|| label.clone())
                })
                .collect()
        };
        for label in targets {
            if MAC_ATTACHED.lock().unwrap().iter().any(|l| l == &label) {
                continue;
            }
            if let Some(wv) = ms.webviews.get(&label) {
                attach_rule_lists_to_webview(wv, &lists);
                mac_attached_mark(&label);
            }
        }
    });
}

/// Attach compiled rule lists (when ready) to a tab configuration.
#[cfg(target_os = "macos")]
fn attach_mac_adblock(cfg: &objc2_web_kit::WKWebViewConfiguration, shell: &Shell) {
    let lists = mac_rule_lists(shell);
    if lists.is_empty() {
        return;
    }
    unsafe {
        let controller: *mut objc2::runtime::AnyObject =
            objc2::msg_send![cfg, userContentController];
        if !controller.is_null() {
            for list in lists {
                let _: () = objc2::msg_send![controller, addContentRuleList: list];
            }
        }
    }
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

/// macOS: keep native rule lists in sync with the tab's current site.
/// Navigating to an allowlisted site (or toggling blocking off) removes
/// them; navigating back re-attaches. Runs on the main thread.
#[cfg(target_os = "macos")]
fn adjust_mac_adblock_for_navigation(shell: &Shell, label: &str, url: &str) {
    let label = label.to_string();
    let url = url.to_string();
    let sh = shell.clone();
    shell.run_on_main(move |ms| {
        let want = crate::adblock::applies_live(&url);
        let attached = MAC_ATTACHED.lock().unwrap().iter().any(|l| l == &label);
        if want == attached {
            // Still kick compilation if lists updated in the background.
            if want {
                let _ = mac_rule_lists(&sh);
            }
            return;
        }
        let Some(wv) = ms.webviews.get(&label) else {
            return;
        };
        if want {
            let lists: Vec<usize> = MAC_RULE_LISTS.lock().unwrap().clone();
            if lists.is_empty() {
                let _ = mac_rule_lists(&sh);
                return;
            }
            attach_rule_lists_to_webview(wv, &lists);
            mac_attached_mark(&label);
        } else {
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
            mac_attached_clear(&label);
        }
    });
}
