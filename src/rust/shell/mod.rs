//! tao + wry + muda thin shell for Pinea.
//!
//! The shell owns the event loop, the main window, every webview and the
//! native menus. The rest of the app (browser, db, gc, perm, e2e) only talks to
//! it through the `Shell` handle (Clone + Send + Sync), which forwards all
//! window/webview work to the main thread and keeps read-only window geometry
//! in a cache so worker threads never block on the main loop.

pub mod assets;
pub mod defaultbrowser;
pub mod devtools;
pub mod ipc;
pub mod menu;
pub mod runtime;
pub mod single_instance;
pub mod webview;
pub mod window;

use crate::browser::{self, AppState, Core};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};

/// Application identifier; also the app data directory name under which
/// `pinea.db` (history, workspaces, sessions) lives.
pub const APP_IDENTIFIER: &str = "cn.zhangjh.pinea";

pub enum UserEvent {
    /// Closure executed on the main thread with exclusive access to MainState.
    Main(Box<dyn FnOnce(&mut MainState) + Send + 'static>),
    /// Native menu item activated (muda).
    Menu(String),
    /// Exit the application cleanly (used by window_ctl close).
    Quit,
}

/// Main-thread-only objects. Never moved out of the event loop thread.
pub struct MainState {
    pub window: Option<tao::window::Window>,
    pub webviews: HashMap<String, wry::WebView>,
    /// Shared WebView data folder (existing WebView2 profile on Windows);
    /// must outlive every webview built from it.
    pub web_context: wry::WebContext,
    /// Keeps the macOS app menu alive for the process lifetime.
    #[cfg(target_os = "macos")]
    pub _menu: Option<muda::Menu>,
}

/// Cached window geometry, updated on the main thread from WindowEvent.
/// Worker threads read it for bounds calculations instead of querying tao.
#[derive(Clone, Copy, Debug)]
pub struct WindowInfo {
    /// Inner size in logical pixels.
    pub width: f64,
    pub height: f64,
    #[allow(dead_code)]
    pub scale: f64,
    pub fullscreen: bool,
}

impl Default for WindowInfo {
    fn default() -> Self {
        WindowInfo {
            width: 1440.0,
            height: 900.0,
            scale: 1.0,
            fullscreen: false,
        }
    }
}

#[derive(Clone)]
pub struct Shell {
    proxy: EventLoopProxy<UserEvent>,
    state: Arc<AppState>,
    win: Arc<Mutex<WindowInfo>>,
    /// Docked DevTools panel (Windows). Read by worker threads in
    /// `browser::bounds_for` to shrink the page webview, written on the main
    /// thread by `shell::devtools`.
    dock: Arc<Mutex<Option<devtools::DockInfo>>>,
    main_thread: ThreadId,
    exited: Arc<AtomicBool>,
}

impl Shell {
    fn new(proxy: EventLoopProxy<UserEvent>, state: Arc<AppState>) -> Self {
        Shell {
            proxy,
            state,
            win: Arc::new(Mutex::new(WindowInfo::default())),
            dock: Arc::new(Mutex::new(None)),
            main_thread: std::thread::current().id(),
            exited: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn devtools_dock(&self) -> Option<devtools::DockInfo> {
        self.dock.lock().unwrap().clone()
    }

    pub fn set_devtools_dock(&self, dock: Option<devtools::DockInfo>) {
        *self.dock.lock().unwrap() = dock;
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    pub fn window_info(&self) -> WindowInfo {
        *self.win.lock().unwrap()
    }

    pub fn set_window_info(&self, info: WindowInfo) {
        *self.win.lock().unwrap() = info;
    }

    pub fn is_main_thread(&self) -> bool {
        std::thread::current().id() == self.main_thread
    }

    /// Schedule a closure on the main thread (fire and forget).
    pub fn run_on_main<F>(&self, f: F)
    where
        F: FnOnce(&mut MainState) + Send + 'static,
    {
        let _ = self.proxy.send_event(UserEvent::Main(Box::new(f)));
    }

    /// Schedule a closure on the main thread and wait for its result.
    ///
    /// Must never be called from the main thread (would self-deadlock); the
    /// debug build asserts, release logs and returns None instead of hanging.
    pub fn run_on_main_sync<T, F>(&self, f: F) -> Option<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut MainState) -> T + Send + 'static,
    {
        if self.is_main_thread() {
            debug_assert!(false, "run_on_main_sync called from the main thread");
            eprintln!("pinea: run_on_main_sync called from main thread; dropped");
            return None;
        }
        if self.exited.load(Ordering::Relaxed) {
            return None;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        if self
            .proxy
            .send_event(UserEvent::Main(Box::new(move |ms| {
                let _ = tx.send(f(ms));
            })))
            .is_err()
        {
            return None;
        }
        // 调试版 E2E 下首次打开页面会同步生成 macOS 内容拦截规则（debug 构建
        // 可能超过 10s），给主线程留足时间；正常运行时保持 10s 超时。
        let timeout = if cfg!(debug_assertions) && std::env::var_os("PINEA_E2E").is_some() {
            Duration::from_secs(45)
        } else {
            Duration::from_secs(10)
        };
        match rx.recv_timeout(timeout) {
            Ok(v) => Some(v),
            Err(_) => None,
        }
    }

    /// Like `run_on_main_sync` but without a timeout, for native modal
    /// dialogs (file/folder pickers) where the user may take as long as
    /// they like. Returns None only if called from the main thread or the
    /// event loop is already gone.
    pub fn run_on_main_blocking<T, F>(&self, f: F) -> Option<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut MainState) -> T + Send + 'static,
    {
        if self.is_main_thread() {
            debug_assert!(false, "run_on_main_blocking called from the main thread");
            eprintln!("pinea: run_on_main_blocking called from main thread; dropped");
            return None;
        }
        if self.exited.load(Ordering::Relaxed) {
            return None;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        if self
            .proxy
            .send_event(UserEvent::Main(Box::new(move |ms| {
                let _ = tx.send(f(ms));
            })))
            .is_err()
        {
            return None;
        }
        rx.recv().ok()
    }

    /// Emit a Rust -> shell UI event; the UI's `listen` callback receives
    /// `{ payload }`.
    pub fn emit<S: Serialize>(&self, event: &str, payload: S) {
        let ev = serde_json::to_string(event).unwrap_or_else(|_| "\"\"".into());
        let pl = serde_json::to_string(&payload).unwrap_or_else(|_| "null".into());
        let js = format!("window.__PINEA__&&window.__PINEA__._emit({ev},{pl})");
        self.eval("main", &js);
    }

    /// Evaluate JS in a webview (main thread, fire and forget).
    pub fn eval(&self, label: &str, js: &str) {
        let label = label.to_string();
        let js = js.to_string();
        self.run_on_main(move |ms| {
            if let Some(wv) = ms.webviews.get(&label) {
                let _ = wv.evaluate_script(&js);
            }
        });
    }

    /// Evaluate JS in a webview and receive the JSON-serialized result.
    /// Debug-only: used by the E2E driver.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub fn eval_with_callback<F>(&self, label: &str, js: &str, cb: F) -> Result<(), String>
    where
        F: Fn(String) + Send + 'static,
    {
        let label = label.to_string();
        let js = js.to_string();
        self.run_on_main(move |ms| {
            if let Some(wv) = ms.webviews.get(&label) {
                let _ = wv.evaluate_script_with_callback(&js, cb);
            }
        });
        Ok(())
    }

    pub fn set_zoom(&self, label: &str, zoom: f64) {
        let label = label.to_string();
        self.run_on_main(move |ms| {
            if let Some(wv) = ms.webviews.get(&label) {
                let _ = wv.zoom(zoom);
            }
        });
    }

    /// Apply two zoom factors back-to-back in the same main-thread turn
    /// (nudge then target), so engines that ignore an identical factor still
    /// repaint at the target zoom.
    pub fn zoom_twice(&self, label: &str, first: f64, second: f64) {
        let label = label.to_string();
        self.run_on_main(move |ms| {
            if let Some(wv) = ms.webviews.get(&label) {
                let _ = wv.zoom(first);
                let _ = wv.zoom(second);
            }
        });
    }

    /// Evaluate JS in a webview and block (with a timeout) for its JSON result.
    /// Must not be called on the main thread.
    pub fn eval_sync(&self, label: &str, js: &str, timeout: Duration) -> Option<String> {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let label = label.to_string();
        let js = js.to_string();
        self.run_on_main(move |ms| {
            if let Some(wv) = ms.webviews.get(&label) {
                let _ = wv.evaluate_script_with_callback(&js, move |v| {
                    let _ = tx.send(v);
                });
            }
        });
        rx.recv_timeout(timeout).ok()
    }

    /// Run a closure with the webview on the main thread and wait for it.
    pub fn with_webview_sync<T, F>(&self, label: &str, f: F) -> Option<T>
    where
        T: Send + 'static,
        F: FnOnce(&wry::WebView) -> T + Send + 'static,
    {
        let label = label.to_string();
        self.run_on_main_sync(move |ms| {
            let wv = ms.webviews.get(&label)?;
            Some(f(wv))
        })
        .flatten()
    }

    /// Freeze/thaw a warm tab's webview. Windows suspends the WebView2
    /// controller (`TrySuspendAsync` / `Resume`); other platforms have no
    /// equivalent, and the GC skips the warm tier there (see
    /// `gc::WARM_FREEZE_SUPPORTED`), so this is a no-op.
    pub fn set_frozen(&self, label: &str, frozen: bool) {
        #[cfg(target_os = "windows")]
        {
            let label = label.to_string();
            self.run_on_main(move |ms| {
                if let Some(wv) = ms.webviews.get(&label) {
                    webview::set_frozen(wv, frozen);
                }
            });
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (label, frozen);
        }
    }

    pub fn set_bounds(&self, label: &str, x: f64, y: f64, w: f64, h: f64) {
        let label = label.to_string();
        let rect = wry::Rect {
            position: wry::dpi::LogicalPosition::new(x, y).into(),
            size: wry::dpi::LogicalSize::new(w, h).into(),
        };
        self.run_on_main(move |ms| {
            if let Some(wv) = ms.webviews.get(&label) {
                let _ = wv.set_bounds(rect);
            }
        });
    }

    pub fn focus(&self, label: &str) {
        let label = label.to_string();
        self.run_on_main(move |ms| {
            if let Some(wv) = ms.webviews.get(&label) {
                let _ = wv.focus();
            }
        });
    }

    /// Remove the webview from MainState and drop it on the main thread
    /// (Windows: closes the WebView2 controller; macOS: removes the subview).
    /// Any inspector attached to it (docked DevTools panel) is closed first.
    pub fn close_webview(&self, label: &str) {
        let label = label.to_string();
        let shell = self.clone();
        self.run_on_main(move |ms| {
            devtools::close(&shell, ms, &label);
            // macOS: tab webviews live in a clipped container; drop it with
            // the webview instead of leaving an empty view in the window.
            #[cfg(target_os = "macos")]
            if let Some(wv) = ms.webviews.get(&label) {
                use wry::WebViewExtMacOS;
                // SAFETY: main thread, live webview.
                unsafe {
                    let obj = &*wv.webview() as *const _ as *mut objc2::runtime::AnyObject;
                    if !obj.is_null() {
                        let container: *mut objc2::runtime::AnyObject =
                            objc2::msg_send![obj, superview];
                        if !container.is_null() {
                            let _: () = objc2::msg_send![container, removeFromSuperview];
                        }
                    }
                }
            }
            #[cfg(target_os = "windows")]
            crate::shell::webview::forget_windows_guard(&label);
            let _ = ms.webviews.remove(&label);
        });
    }

    pub fn print(&self, label: &str) {
        let label = label.to_string();
        self.run_on_main(move |ms| {
            if let Some(wv) = ms.webviews.get(&label) {
                let _ = wv.print();
            }
        });
    }

    /// Open (or focus) the embedded inspector for `label`. On Windows the
    /// WebView2 DevTools window is re-parented into the main window as a
    /// docked panel (see `devtools`); other platforms defer to wry.
    pub fn open_devtools(&self, label: &str) {
        let label = label.to_string();
        let shell = self.clone();
        self.run_on_main(move |ms| {
            devtools::open(&shell, ms, &label);
        });
    }

    /// Close the inspector for `label` (docked panel on Windows; wry's own
    /// devtools elsewhere). The page re-expands to the full content area.
    pub fn close_devtools(&self, label: &str) {
        let label = label.to_string();
        let shell = self.clone();
        self.run_on_main(move |ms| {
            devtools::close(&shell, ms, &label);
        });
    }

    pub fn is_devtools_open(&self, label: &str) -> bool {
        let label = label.to_string();
        self.run_on_main_sync(move |ms| devtools::is_open(ms, &label))
            .unwrap_or(false)
    }

    /// F12: switch the inspector between the embedded panel and WebView2's
    /// native separate window (see `devtools::toggle_separate`).
    pub fn toggle_devtools_separate(&self, label: &str) {
        let label = label.to_string();
        let shell = self.clone();
        self.run_on_main(move |ms| {
            devtools::toggle_separate(&shell, ms, &label);
        });
    }

    pub fn quit(&self) {
        self.exited.store(true, Ordering::Relaxed);
        let _ = self.proxy.send_event(UserEvent::Quit);
    }
}

/// Application data directory for identifier `cn.zhangjh.pinea`:
/// - Windows: %APPDATA%\cn.zhangjh.pinea
/// - macOS:   ~/Library/Application Support/cn.zhangjh.pinea
/// - Linux:   $XDG_DATA_HOME/cn.zhangjh.pinea (fallback ~/.local/share/...)
pub fn app_data_dir() -> std::path::PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.is_empty() {
                return std::path::PathBuf::from(appdata).join(APP_IDENTIFIER);
            }
        }
        std::path::PathBuf::from(APP_IDENTIFIER)
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return std::path::PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join(APP_IDENTIFIER);
            }
        }
        std::path::PathBuf::from(APP_IDENTIFIER)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.is_empty() {
                return std::path::PathBuf::from(xdg).join(APP_IDENTIFIER);
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return std::path::PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join(APP_IDENTIFIER);
            }
        }
        std::path::PathBuf::from(APP_IDENTIFIER)
    }
}

fn read_window_info(window: &tao::window::Window) -> WindowInfo {
    let scale = window.scale_factor();
    let size = window.inner_size();
    WindowInfo {
        width: size.width as f64 / scale,
        height: size.height as f64 / scale,
        scale,
        fullscreen: window.fullscreen().is_some(),
    }
}

/// Open links the OS handed us (startup argv + later handoffs from a second
/// process) as new tabs in the current workspace.
///
/// A poll thread rather than a direct call from the pipe thread: at launch time
/// the window/webviews may not exist yet, and every link has to go through the
/// same path that the UI's `open_url` command uses.
fn spawn_launch_pump(shell: Shell) {
    std::thread::spawn(move || loop {
        let urls = single_instance::take();
        if !urls.is_empty() {
            for url in urls {
                let opts = browser::OpenOpts {
                    force_new: true,
                    ..Default::default()
                };
                if let Err(e) = browser::open_url_internal(&shell, &url, opts) {
                    eprintln!("pinea: cannot open launch url {url}: {e}");
                }
            }
            // The user clicked a link in another app: bring Pinea forward.
            shell.run_on_main(|ms| {
                if let Some(w) = ms.window.as_ref() {
                    w.set_minimized(false);
                    w.set_focus();
                }
            });
        }
        std::thread::sleep(Duration::from_millis(200));
    });
}

/// Entry point called from lib.rs. Builds the tao event loop, opens the
/// existing DB, creates the main window + shell webview and runs the loop.
pub fn run() {
    crate::gc::capture_baseline();

    // Default-browser launches (`pinea.exe <url>`): hand the links to a running
    // instance and exit, so a link click never produces a second window with a
    // second GC on the same database.
    let launch = single_instance::launch_urls();
    if single_instance::handoff(&launch) {
        return;
    }
    for url in launch {
        single_instance::queue(url);
    }
    single_instance::serve();
    crate::adblock::refresh_rules_in_background();

    let data_dir = app_data_dir();
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        eprintln!("pinea: cannot create data dir {}: {e}", data_dir.display());
    }
    let db_path = data_dir.join("pinea.db");
    let conn = match crate::db::open(&db_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pinea: cannot open {}: {e}", db_path.display());
            return;
        }
    };
    let mut core = Core::new(conn);
    core.vault = crate::vault::Vault::new(Some(data_dir.join("vault.db")));
    // Session restore: persisted live/warm tabs become cold on launch.
    let _ = core.db.execute(
        "UPDATE nodes SET state = 'cold' WHERE state IN ('live', 'warm')",
        [],
    );
    let state = Arc::new(AppState(Mutex::new(core)));

    let mut el_builder = EventLoopBuilder::<UserEvent>::with_user_event();
    let event_loop = el_builder.build();
    let proxy = event_loop.create_proxy();
    let shell = Shell::new(proxy.clone(), state);

    // Route muda menu events through the event loop so they are handled on
    // the main thread and dispatched to worker threads from there.
    {
        let proxy = proxy.clone();
        muda::MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            let _ = proxy.send_event(UserEvent::Menu(event.id.0.clone()));
        })));
    }

    crate::shortcuts::install(&shell);
    crate::sync::start_background(shell.clone());

    let mut main_state: Option<MainState> = None;
    let mut main_window_id: Option<tao::window::WindowId> = None;

    event_loop.run(move |event, elwt, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                webview::set_event_loop_target(elwt);
                #[cfg(target_os = "macos")]
                window::set_dock_icon();
                let window = match window::build_main_window(elwt) {
                    Ok(w) => w,
                    Err(e) => {
                        eprintln!("pinea: window creation failed: {e}");
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                };
                main_window_id = Some(window.id());
                shell.set_window_info(read_window_info(&window));

                let mut ms = MainState {
                    window: Some(window),
                    webviews: HashMap::new(),
                    web_context: wry::WebContext::new(webview::shared_data_dir()),
                    #[cfg(target_os = "macos")]
                    _menu: None,
                };

                let shell_result = {
                    let MainState {
                        window, web_context, ..
                    } = &mut ms;
                    webview::build_shell_webview(&shell, window.as_ref().unwrap(), web_context)
                };
                match shell_result {
                    Ok(wv) => {
                        ms.webviews.insert("main".into(), wv);
                    }
                    Err(e) => {
                        eprintln!("pinea: shell webview creation failed: {e}");
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }

                #[cfg(target_os = "macos")]
                {
                    ms._menu = menu::build_app_menu();
                }

                main_state = Some(ms);

                crate::gc::spawn_gc(shell.clone());
                // （先于浏览器 UI 的探测）新构建首次启动时清掉失效的 TCC 授权。
                #[cfg(target_os = "macos")]
                {
                    let st = shell.state();
                    let core = st.0.lock().unwrap();
                    crate::chrome_import::reset_stale_tcc_on_upgrade(&core.db);
                }
                browser::restore_session(&shell);
                // macOS: links from other apps arrive as GetURL Apple Events,
                // not argv (Windows/Linux are handled by the launcher path).
                single_instance::install_url_events();
                spawn_launch_pump(shell.clone());
                browser::emit_state(&shell);
                #[cfg(debug_assertions)]
                crate::e2e::maybe_spawn(shell.clone());
            }
            Event::UserEvent(UserEvent::Main(f)) => {
                if let Some(ms) = main_state.as_mut() {
                    f(ms);
                }
            }
            Event::UserEvent(UserEvent::Menu(id)) => {
                let shell = shell.clone();
                runtime::spawn_blocking(move || crate::handle_menu(&shell, &id));
            }
            Event::UserEvent(UserEvent::Quit) => {
                webview::close_all_popups();
                devtools::shutdown(&shell);
                if let Some(ms) = main_state.as_mut() {
                    ms.webviews.clear();
                    ms.window = None;
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                window_id, event, ..
            } => match event {
                WindowEvent::CloseRequested => {
                    if main_window_id == Some(window_id) {
                        webview::close_all_popups();
                        devtools::shutdown(&shell);
                        if let Some(ms) = main_state.as_mut() {
                            ms.webviews.clear();
                            ms.window = None;
                        }
                        *control_flow = ControlFlow::Exit;
                    } else {
                        // Popup windows (sized window.open): close webview +
                        // window only; the main window and tabs stay.
                        webview::close_popup_by_window(window_id);
                    }
                }
                WindowEvent::Destroyed => {
                    if main_window_id == Some(window_id) {
                        webview::close_all_popups();
                        devtools::shutdown(&shell);
                        *control_flow = ControlFlow::Exit;
                    } else {
                        webview::close_popup_by_window(window_id);
                    }
                }
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    if main_window_id == Some(window_id) {
                        let info = main_state
                            .as_ref()
                            .and_then(|ms| ms.window.as_ref())
                            .map(read_window_info)
                            .unwrap_or_default();
                        shell.set_window_info(info);
                        // Keep the shell webview filling the window, then re-layout
                        // child page webviews to the new size.
                        shell.set_bounds("main", 0.0, 0.0, info.width, info.height);
                        browser::apply_layout(&shell);
                    } else {
                        webview::resize_popup_window(window_id);
                    }
                }
                _ => {}
            },
            Event::LoopDestroyed => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
