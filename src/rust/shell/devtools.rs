//! Embedded DevTools panel ("审查元素 / 开发者工具 / 控制台").
//!
//! Goal: match Edge / Chrome's docked DevTools — the inspector lives inside
//! the browser window as a panel tiled with the page, not as a separate
//! top-level window.
//!
//! Windows (WebView2): there is no docking API. `OpenDevToolsWindow` always
//! creates a separate top-level `Chrome_WidgetWin_1` window owned by the
//! msedgewebview2.exe browser process. Pinea therefore:
//!   1. snapshots existing DevTools windows, calls `wv.open_devtools()`, and
//!      polls (worker thread) for the newly created DevTools window;
//!   2. re-parents it (`SetParent`) into a Pinea-owned frame window docked at
//!      the bottom of the page content area, strips the popup/caption styles
//!      and switches it to `WS_CHILD`;
//!   3. shrinks the tab webview (`browser::bounds_for` subtracts the panel
//!      height) so page and panel tile the content region, and moves the
//!      frame on every layout pass / window resize.
//!
//! Chromium draws the DevTools window's caption bar itself (removing
//! `WS_CAPTION` does not remove it — it is painted by the DevTools window's
//! compositor, including its own minimize/maximize/close buttons). The frame
//! clips it away instead: the DevTools window is positioned shifted up by
//! its caption strip (and shifted left/up by Chromium's invisible resize
//! border), so only the DevTools toolbar + content show inside the frame.
//! Those insets are measured from the DevTools window's
//! `Chrome_RenderWidgetHostHWND` child at dock time, with a DPI-scaled
//! fallback, so a WebView2 update that changes the frame metrics still lines
//! up.
//!
//! Because that also crops Chromium's own close button, the dock gets a
//! Pinea-drawn title bar with a clickable close button (`DOCK_BAR_H` CSS px
//! at the top of the dock). It is rendered by the shell UI webview
//! (`#devtools-bar`, positioned from Rust via `window.__pineaDockBar`), not
//! as a GDI child window: WebView2's DirectComposition surface covers
//! Pinea-owned GDI siblings, so a native-drawn strip would be invisible and
//! unclickable. The clip frame starts below the bar; clicking the bar's close
//! button calls the `close_devtools` IPC command.
//!
//!   4. installs an out-of-context `EVENT_OBJECT_DESTROY` WinEvent hook on the
//!      DevTools window's process: closing DevTools from its own close
//!      button / Ctrl+W destroys only that window, so without the hook the
//!      frame and the shrunken page would outlive it. The hook tears the
//!      frame down and re-lays out the page as if `close()` had been called.
//!
//! The shell UI webview (`"main"`) keeps WebView2's separate DevTools window
//! (it has no page content area to dock into), and `show_console` cannot
//! select the Console panel on Windows — WebView2 exposes no API for that
//! (same as before docking; macOS uses WKInspector's `showConsole`).
//!
//! Every window Pinea opens is recorded (`State::Docked` / `State::Native`):
//! "another window titled DevTools in some msedgewebview2 process" is never
//! treated as ours, so closing DevTools here cannot hit another instance's,
//! a popup's or the shell UI's window.
//!
//! macOS: WKWebView's `WKInspector` docks inside the tab webview natively
//! (see `lib.rs::show_devtools`), so no native code is needed here.
//! Linux (webkit2gtk): no docking support — WebKitGTK opens its inspector as
//! a separate window (engine default, not changed here).

use super::{MainState, Shell};

/// Docked panel height as a fraction of the content area (the region below
/// the top bar). Bottom-docked, like Edge's default DevTools layout.
pub const DOCK_RATIO: f64 = 0.45;

/// Height (CSS px) of the dock title bar drawn by the shell UI at the top of
/// the docked panel. Chromium's own caption — which carries its close button —
/// is cropped away with the rest of the native frame (see `win::compute_geom`),
/// and a Pinea-owned GDI child window cannot paint above WebView2's
/// DirectComposition surface, so the bar + close button live in the shell UI
/// webview (`#devtools-bar`) and are positioned from Rust with the exact dock
/// rect (`window.__pineaDockBar`). The DevTools clip frame starts below it.
pub const DOCK_BAR_H: f64 = 28.0;

/// Description shared with worker threads (`browser::bounds_for`) so page
/// bounds leave room for the docked panel.
#[derive(Clone, Debug)]
pub struct DockInfo {
    pub ratio: f64,
}

/// Height (logical px) the docked panel takes out of a content area of
/// `content_h` logical px. Quantized through physical pixels so the page
/// webview bounds (`browser::bounds_for`) and the Win32 frame layout
/// (`win::layout`) agree at fractional DPI scales.
pub fn dock_height(content_h: f64, scale: f64, ratio: f64) -> f64 {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let content_px = (content_h.max(0.0) * scale).round();
    let dock_px = (content_px * ratio).round();
    dock_px / scale
}

/// Open the inspector for `label` (main thread). Windows docks it; other
/// platforms use the engine's own webview devtools (macOS is driven by
/// `show_devtools` in `lib.rs`, Linux opens WebKitGTK's separate inspector).
pub fn open(shell: &Shell, ms: &mut MainState, label: &str) {
    #[cfg(target_os = "windows")]
    {
        win::open(shell, ms, label);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = shell;
        if let Some(wv) = ms.webviews.get(label) {
            wv.open_devtools();
        }
    }
}

/// Close the inspector for `label` (main thread). Used by the menu / address-bar
/// quick-find toggle and whenever a tab is hidden, switched away from, or its webview
/// is about to be dropped.
pub fn close(shell: &Shell, ms: &mut MainState, label: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = ms;
        win::close(shell, label, true);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = shell;
        if let Some(wv) = ms.webviews.get(label) {
            if wv.is_devtools_open() {
                wv.close_devtools();
            }
        }
    }
}

/// Whether the inspector for `label` is currently open (main thread).
pub fn is_open(ms: &mut MainState, label: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        let _ = ms;
        win::is_open(label)
    }
    #[cfg(not(target_os = "windows"))]
    {
        ms.webviews
            .get(label)
            .map(|wv| wv.is_devtools_open())
            .unwrap_or(false)
    }
}

/// Tear down any docked panel without re-laying out. Called when the main
/// window is closing / the app exits (the frame is a child of that window and
/// goes away with it; the DevTools window is closed through its own process).
pub fn shutdown(shell: &Shell) {
    shell.set_devtools_dock(None);
    #[cfg(target_os = "windows")]
    win::shutdown();
    #[cfg(not(target_os = "windows"))]
    let _ = shell;
}

/// Keep the docked panel anchored after any layout change (window resize,
/// sidebar toggle, UI zoom). Runs on the main thread, called from
/// `browser::apply_layout`.
pub fn layout_with(shell: &Shell, sidebar_w: f64, ui_zoom: f64) {
    #[cfg(target_os = "windows")]
    win::layout(shell, sidebar_w, ui_zoom);
    #[cfg(not(target_os = "windows"))]
    let _ = (shell, sidebar_w, ui_zoom);
}

/// F12: toggle between the embedded panel and WebView2's native separate
/// window. WebView2 disables browser accelerators (`with_browser_accelerator_keys(false)`),
/// so its own F12 / Ctrl+Shift+I never fire; the shared shortcut table routes
/// F12 here instead. No menu / quick-find entry: DevTools is a low-frequency
/// feature and the default stays embedded.
pub fn toggle_separate(shell: &Shell, ms: &mut MainState, label: &str) {
    #[cfg(target_os = "windows")]
    win::toggle_separate(shell, ms, label);
    #[cfg(not(target_os = "windows"))]
    {
        // macOS WKInspector docks natively (no public dock-side / detach API
        // exercised here), Linux WebKitGTK always opens a separate inspector:
        // F12 just opens the engine's own inspector, same as `open`.
        let _ = shell;
        if let Some(wv) = ms.webviews.get(label) {
            wv.open_devtools();
        }
    }
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use crate::browser::TOPBAR_H;
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{CloseHandle, RECT};
    use windows_sys::Win32::Graphics::Gdi::{GetSysColorBrush, COLOR_WINDOW};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, EVENT_OBJECT_DESTROY,
        FindWindowExW, GetAncestor, GetClassNameW, GetClientRect, GetParent, GetWindowLongPtrW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
        PostMessageW, RegisterClassExW, SetForegroundWindow, SetParent, SetWindowLongPtrW,
        SetWindowPos,
        ShowWindow, WINEVENT_OUTOFCONTEXT, WNDCLASSEXW, GA_ROOT, GWL_EXSTYLE, GWL_STYLE, HWND_TOP,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
        WM_CLOSE,
        WS_BORDER, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DLGFRAME,
        WS_EX_APPWINDOW, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_STATICEDGE,
        WS_EX_TOOLWINDOW, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
        WS_THICKFRAME, WS_VISIBLE,
    };

    type Hwnd = windows_sys::Win32::Foundation::HWND;

    /// Frame window class registered in Pinea's own process (main thread).
    const FRAME_CLASS: &str = "PineaDevtoolsDock";

    /// Chromium's renderer host child inside the DevTools window; its rect
    /// tells us the caption strip + invisible resize border to crop.
    const RENDER_HOST_CLASS: &str = "Chrome_RenderWidgetHostHWND";

    #[derive(Clone, Copy, Debug, Default)]
    struct Insets {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    /// Screen rect of the DevTools window before docking, used to restore it
    /// as a native top-level window when the user presses F12.
    #[derive(Clone, Copy, Debug)]
    struct WinRect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }

    impl WinRect {
        fn of(hwnd: Hwnd) -> Self {
            let mut r = zero_rect();
            if unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
                return Self { x: 0, y: 0, w: 960, h: 640 };
            }
            Self {
                x: r.left,
                y: r.top,
                w: (r.right - r.left).max(1),
                h: (r.bottom - r.top).max(1),
            }
        }
    }

    struct Panel {
        label: String,
        main: Hwnd,
        /// DevTools window (Chrome_WidgetWin_1, msedgewebview2.exe process).
        dev: Hwnd,
        /// Pinea-owned clipping frame, child of the main window.
        frame: Hwnd,
        insets: Insets,
        /// DPI scale `insets` was measured at; re-measured when it changes.
        scale: f64,
        /// Style / screen rect before docking, to restore the native window.
        orig_style: u32,
        orig_ex: u32,
        orig_rect: WinRect,
        /// Out-of-context destroy hook on the DevTools window's process, so a
        /// DevTools-initiated close (its own close button, Ctrl+W, F12 inside
        /// DevTools) tears the frame down instead of leaving a stale dock.
        hook: HWINEVENTHOOK,
    }

    enum State {
        Idle,
        /// `open_devtools` was issued; a worker thread is waiting for the
        /// DevTools window to appear before docking / recording it.
        Pending {
            label: String,
            seq: u64,
            mode: Mode,
            /// Cancelled while the window was being created (tab switched /
            /// closed): the poll thread closes the window on arrival. The
            /// state stays `Pending` until then so a newer `open` waits
            /// instead of racing a second, indistinguishable window.
            cancelled: bool,
        },
        Docked(Panel),
        /// WebView2's own separate DevTools window (F12 pop-out, shell UI
        /// webview), tracked so later toggles / tab switches / shutdown only
        /// ever touch windows this app created.
        Native { label: String, dev: Hwnd },
    }

    /// What a pending `open` should do with the window it creates.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mode {
        /// Re-parent into the docked frame.
        Dock,
        /// Keep WebView2's top-level window, just remember its handle.
        Native,
    }

    thread_local! {
        /// Main-thread-only state (HWNDs belong to the main thread / the
        /// msedgewebview2 UI thread).
        static STATE: RefCell<State> = const { RefCell::new(State::Idle) };

        /// Shell handle for the WinEvent hook callback, which has no user
        /// data pointer. Set while a panel is docked, cleared in `teardown`.
        static HOOK_SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };

        /// Last geometry payload sent to the shell UI's `__pineaDockBar`
        /// (`"null"` hides it), so resize passes don't spam JS evaluation.
        static LAST_BAR: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    /// Out-of-context WinEvent hook callback (runs on the thread that
    /// installed the hook = our main thread, while it pumps messages). Only
    /// reacts to the destruction of the currently docked DevTools window and
    /// defers the actual cleanup to the event loop.
    unsafe extern "system" fn on_destroy_event(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: Hwnd,
        _id_object: i32,
        _id_child: i32,
        _thread: u32,
        _time: u32,
    ) {
        if event != EVENT_OBJECT_DESTROY {
            return;
        }
        let ours = STATE.with(|s| matches!(&*s.borrow(), State::Docked(p) if p.dev == hwnd));
        if !ours {
            return;
        }
        let Some(shell) = HOOK_SHELL.with(|s| s.borrow().clone()) else {
            return;
        };
        let s = shell.clone();
        let hwnd = hwnd as isize;
        shell.run_on_main(move |ms| handle_dev_destroyed(&s, ms, hwnd as Hwnd));
    }

    /// The docked DevTools window was destroyed from the inside (the DevTools
    /// frontend's own close button / Ctrl+W / F12): drop the now-empty frame
    /// and give the space back to the page.
    fn handle_dev_destroyed(shell: &Shell, _ms: &mut MainState, dev: Hwnd) {
        let panel = STATE.with(|s| {
            let mut b = s.borrow_mut();
            if matches!(&*b, State::Docked(p) if p.dev == dev) {
                match std::mem::replace(&mut *b, State::Idle) {
                    State::Docked(p) => Some(p),
                    _ => None,
                }
            } else {
                None
            }
        });
        let Some(p) = panel else {
            return;
        };
        unsafe {
            if !p.hook.is_null() {
                UnhookWinEvent(p.hook);
            }
            if IsWindow(p.frame) != 0 {
                DestroyWindow(p.frame);
            }
        }
        HOOK_SHELL.with(|s| *s.borrow_mut() = None);
        shell.set_devtools_dock(None);
        emit_bar(shell, None);
        crate::browser::apply_layout(shell);
    }

    /// Makes every pending open identifiable: a poll thread only docks when
    /// its `seq` is still the one recorded in `State::Pending`.
    static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);

    fn next_seq() -> u64 {
        NEXT_SEQ.fetch_add(1, Ordering::SeqCst)
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn class_of(hwnd: Hwnd) -> String {
        let mut buf = [0u16; 128];
        let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    fn title_of(hwnd: Hwnd) -> String {
        let mut buf = [0u16; 512];
        let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// DevTools window titles: the WebView2 runtime titles them
    /// "DevTools - <origin>"; localized Chromium builds use "开发人员工具"/"開發人員工具".
    fn is_devtools_title(title: &str) -> bool {
        title.starts_with("DevTools")
            || title.starts_with("开发人员工具")
            || title.starts_with("開發人員工具")
    }

    /// True when the window's owning process image is msedgewebview2.exe
    /// (guards against matching another Chromium browser's window).
    fn is_webview2_process(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        unsafe {
            let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if proc.is_null() {
                return false;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(proc, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(proc);
            if ok == 0 {
                return false;
            }
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            path.to_ascii_lowercase().ends_with("msedgewebview2.exe")
        }
    }

    unsafe extern "system" fn enum_top_cb(hwnd: Hwnd, lparam: isize) -> BOOL {
        let list = &mut *(lparam as *mut Vec<Hwnd>);
        list.push(hwnd);
        1
    }

    fn is_devtools_window(hwnd: Hwnd) -> bool {
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return false;
        }
        if class_of(hwnd) != "Chrome_WidgetWin_1" {
            return false;
        }
        if !is_devtools_title(&title_of(hwnd)) {
            return false;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        is_webview2_process(pid)
    }

    /// DevTools windows already on screen before `OpenDevToolsWindow` is
    /// called (so we only ever pick up the one created by this call).
    fn snapshot_devtools_windows() -> HashSet<isize> {
        let mut all: Vec<Hwnd> = Vec::new();
        unsafe { EnumWindows(Some(enum_top_cb), &mut all as *mut Vec<Hwnd> as isize) };
        all.into_iter()
            .filter(|&h| is_devtools_window(h))
            .map(|h| h as isize)
            .collect()
    }

    fn find_new_devtools(pre: &HashSet<isize>) -> Option<Hwnd> {
        let mut all: Vec<Hwnd> = Vec::new();
        unsafe { EnumWindows(Some(enum_top_cb), &mut all as *mut Vec<Hwnd> as isize) };
        all.into_iter()
            .find(|h| !pre.contains(&(*h as isize)) && is_devtools_window(*h))
    }

    fn zero_rect() -> RECT {
        RECT { left: 0, top: 0, right: 0, bottom: 0 }
    }

    /// Normalize the DevTools window into a borderless child (no caption, no
    /// resize frame, not a taskbar / Alt-Tab window).
    fn make_child_style(dev: Hwnd) -> (u32, u32) {
        unsafe {
            let style = GetWindowLongPtrW(dev, GWL_STYLE) as u32;
            let ex = GetWindowLongPtrW(dev, GWL_EXSTYLE) as u32;
            let style_strip = WS_POPUP
                | WS_CAPTION
                | WS_THICKFRAME
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_SYSMENU
                | WS_BORDER
                | WS_DLGFRAME;
            let new_style = (style & !style_strip)
                | WS_CHILD
                | WS_VISIBLE
                | WS_CLIPSIBLINGS
                | WS_CLIPCHILDREN;
            let ex_strip = WS_EX_APPWINDOW
                | WS_EX_WINDOWEDGE
                | WS_EX_CLIENTEDGE
                | WS_EX_DLGMODALFRAME
                | WS_EX_STATICEDGE;
            let new_ex = (ex & !ex_strip) | WS_EX_TOOLWINDOW;
            SetWindowLongPtrW(dev, GWL_EXSTYLE, new_ex as isize);
            SetWindowLongPtrW(dev, GWL_STYLE, new_style as isize);
            (style, ex)
        }
    }

    /// Chromium's own caption strip + invisible resize border around the
    /// DevTools web contents, in physical pixels. Measured from the renderer
    /// host child; falls back to DPI-scaled constants (30/7/6/6 logical px:
    /// caption, left, right, bottom) when that child is not present.
    fn measure_insets(dev: Hwnd, scale: f64) -> Insets {
        let mut wr = zero_rect();
        if unsafe { GetWindowRect(dev, &mut wr) } != 0 {
            let host_cls = wide(RENDER_HOST_CLASS);
            let host =
                unsafe { FindWindowExW(dev, std::ptr::null_mut(), host_cls.as_ptr(), std::ptr::null()) };
            if !host.is_null() {
                let mut hr = zero_rect();
                if unsafe { GetWindowRect(host, &mut hr) } != 0 {
                    let ins = Insets {
                        left: hr.left - wr.left,
                        top: hr.top - wr.top,
                        right: wr.right - hr.right,
                        bottom: wr.bottom - hr.bottom,
                    };
                    // Sanity: the measured frame must look like a caption +
                    // thin border, not an unrelated/garbage rect.
                    if ins.left >= 0
                        && ins.top > 0
                        && ins.right >= 0
                        && ins.bottom >= 0
                        && ins.left <= 64
                        && ins.top <= 96
                        && ins.right <= 64
                        && ins.bottom <= 64
                    {
                        return ins;
                    }
                }
            }
        }
        let s = if scale > 0.0 { scale } else { 1.0 };
        Insets {
            left: (7.0 * s).round() as i32,
            top: (30.0 * s).round() as i32,
            right: (6.0 * s).round() as i32,
            bottom: (6.0 * s).round() as i32,
        }
    }

    fn ensure_frame_class() {
        // Registering an already-registered class fails harmlessly (class
        // atom error), so this is safe to call for every dock.
        let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
        let class = wide(FRAME_CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(DefWindowProcW),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        unsafe { RegisterClassExW(&wc) };
    }

    fn create_frame(main: Hwnd, x: i32, y: i32, w: i32, h: i32) -> Option<Hwnd> {
        ensure_frame_class();
        let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
        let class = wide(FRAME_CLASS);
        let empty = wide("");
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                empty.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                main,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            None
        } else {
            Some(hwnd)
        }
    }

    struct FrameGeom {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }

    /// Title-bar rect (physical px, main window client coords) handed to the
    /// shell UI overlay `#devtools-bar`.
    struct BarGeom {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }

    /// Frame + title-bar rects (physical pixels) inside the main window's
    /// client area: bottom-docked over the page content area (right of the
    /// sidebar, below the top bar, left of the AI panel). The top `DOCK_BAR_H`
    /// logical px of the dock belongs to the shell-UI title bar; the clip frame
    /// (which hosts the DevTools window) starts below it so Chromium's caption
    /// stays cropped.
    fn compute_geom(
        main: Hwnd,
        sidebar_w: f64,
        ui_zoom: f64,
        ai_panel_w: f64,
        scale: f64,
    ) -> Option<(FrameGeom, BarGeom)> {
        let mut rc = zero_rect();
        if unsafe { GetClientRect(main, &mut rc) } == 0 {
            return None;
        }
        let cw = rc.right - rc.left;
        let ch = rc.bottom - rc.top;
        if cw <= 0 || ch <= 0 {
            return None;
        }
        let top_px = (TOPBAR_H * ui_zoom * scale).round() as i32;
        let x = (sidebar_w * scale).round() as i32;
        let panel_px = (ai_panel_w * scale).round() as i32;
        let content_w = (cw - x - panel_px).max(120);
        let content_h = (ch - top_px).max(120);
        let dock_h = ((content_h as f64 * DOCK_RATIO).round() as i32).max(1);
        let dock_top = top_px + content_h - dock_h;
        let bar_h = ((DOCK_BAR_H * ui_zoom * scale).round() as i32).clamp(0, dock_h);
        let frame = FrameGeom {
            x,
            y: dock_top + bar_h,
            w: content_w,
            h: (dock_h - bar_h).max(1),
        };
        let bar = BarGeom { x, y: dock_top, w: content_w, h: bar_h };
        Some((frame, bar))
    }

    /// Size and position the DevTools window inside the frame so that
    /// Chromium's caption strip and resize border sit outside the frame's
    /// client rect and are clipped away.
    fn place_dev_inside(dev: Hwnd, insets: &Insets, w: i32, h: i32) {
        unsafe {
            SetWindowPos(
                dev,
                std::ptr::null_mut(),
                -insets.left,
                -insets.top,
                w + insets.left + insets.right,
                h + insets.top + insets.bottom,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    /// Give keyboard focus to the docked DevTools window (it lives on the
    /// msedgewebview2 UI thread, so its thread input queue must be attached
    /// for SetFocus to apply).
    fn focus_window(hwnd: Hwnd) {
        unsafe {
            let cur = GetCurrentThreadId();
            let target = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
            let attached = target != 0 && target != cur && AttachThreadInput(cur, target, 1) != 0;
            let root = GetAncestor(hwnd, GA_ROOT);
            if !root.is_null() {
                SetForegroundWindow(root);
            }
            SetFocus(hwnd);
            if attached {
                AttachThreadInput(cur, target, 0);
            }
        }
    }

    fn teardown(panel: &Panel) {
        unsafe {
            if !panel.hook.is_null() {
                UnhookWinEvent(panel.hook);
            }
            if IsWindow(panel.dev) != 0 {
                // Detach from the frame before closing: the DevTools window
                // belongs to the msedgewebview2 process, so let it run its
                // own close path (WM_CLOSE) instead of being destroyed as a
                // child of our frame.
                ShowWindow(panel.dev, SW_HIDE);
                SetParent(panel.dev, std::ptr::null_mut());
                PostMessageW(panel.dev, WM_CLOSE, 0, 0);
            }
            if IsWindow(panel.frame) != 0 {
                DestroyWindow(panel.frame);
            }
        }
        HOOK_SHELL.with(|s| *s.borrow_mut() = None);
    }

    fn sidebar_zoom(shell: &Shell) -> (f64, f64, f64) {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        (core.sidebar_w, core.ui_zoom, core.ai_panel_w)
    }

    /// Position (or hide) the shell UI's `#devtools-bar` overlay. Coordinates
    /// are converted from physical pixels to the shell webview's CSS pixels
    /// (divide by DPI scale and UI zoom) so the bar aligns exactly with the
    /// dock frame below it.
    fn emit_bar(shell: &Shell, bar: Option<(&BarGeom, f64)>) {
        let payload = match bar {
            None => "null".to_string(),
            Some((b, denom)) => {
                let d = if denom > 0.0 { denom } else { 1.0 };
                let round3 = |v: f64| (v * 1000.0).round() / 1000.0;
                format!(
                    "{{\"left\":{},\"top\":{},\"width\":{},\"height\":{}}}",
                    round3(b.x as f64 / d),
                    round3(b.y as f64 / d),
                    round3(b.w as f64 / d),
                    round3(b.h as f64 / d),
                )
            }
        };
        let changed = LAST_BAR.with(|c| {
            let mut c = c.borrow_mut();
            if c.as_deref() == Some(payload.as_str()) {
                false
            } else {
                *c = Some(payload.clone());
                true
            }
        });
        if changed {
            let js = format!("window.__pineaDockBar&&window.__pineaDockBar({payload})");
            shell.eval("main", &js);
        }
    }

    /// Re-anchor frame + DevTools window to the current window/sidebar size
    /// (main thread only). Also re-measures the caption/border insets when the
    /// DPI scale changed (window moved to another monitor), and keeps the
    /// shell UI title bar in sync (hidden whenever no panel is docked).
    pub(super) fn layout(shell: &Shell, sidebar_w: f64, ui_zoom: f64) {
        let info = shell.window_info();
        let scale = if info.scale > 0.0 { info.scale } else { 1.0 };
        let ai_panel_w = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            core.ai_panel_w
        };
        let Some((frame, dev, insets, g, bar)) = STATE.with(|s| {
            let mut b = s.borrow_mut();
            let State::Docked(p) = &mut *b else {
                return None;
            };
            if unsafe { IsWindow(p.main) } == 0
                || unsafe { IsWindow(p.dev) } == 0
                || unsafe { IsWindow(p.frame) } == 0
            {
                return None;
            }
            if (p.scale - scale).abs() > 1e-9 {
                p.insets = measure_insets(p.dev, scale);
                p.scale = scale;
            }
            let (g, bar) = compute_geom(p.main, sidebar_w, ui_zoom, ai_panel_w, scale)?;
            Some((p.frame, p.dev, p.insets, g, bar))
        }) else {
            emit_bar(shell, None);
            return;
        };
        unsafe {
            // HWND_TOP: the frame must sit above the shell webview (which
            // fills the whole window) and the tab webviews.
            SetWindowPos(
                frame,
                HWND_TOP,
                g.x,
                g.y,
                g.w,
                g.h,
                SWP_NOACTIVATE,
            );
        }
        place_dev_inside(dev, &insets, g.w, g.h);
        emit_bar(shell, Some((&bar, scale * ui_zoom)));
    }

    /// Dock `dev` (the freshly created DevTools window) for the tab webview
    /// `label` (main thread only).
    fn dock(shell: &Shell, ms: &mut MainState, label: &str, dev: Hwnd) -> Result<(), String> {
        let main = ms
            .window
            .as_ref()
            .map(|w| w.hwnd() as Hwnd)
            .filter(|h| !h.is_null())
            .ok_or("no main window")?;
        let (sidebar_w, ui_zoom, ai_panel_w) = sidebar_zoom(shell);
        let info = shell.window_info();
        let scale = if info.scale > 0.0 { info.scale } else { 1.0 };
        let (geom, _bar) =
            compute_geom(main, sidebar_w, ui_zoom, ai_panel_w, scale).ok_or("no client rect")?;
        let orig_rect = WinRect::of(dev);
        let insets = measure_insets(dev, scale);

        let frame = create_frame(main, geom.x, geom.y, geom.w, geom.h)
            .ok_or("frame window creation failed")?;
        let (orig_style, orig_ex) = make_child_style(dev);
        unsafe { SetParent(dev, frame) };
        if unsafe { GetParent(dev) } != frame {
            // Undo the style surgery: leave the DevTools window as the
            // separate window WebView2 created instead of a parentless
            // `WS_CHILD` (which would vanish and could not be restored).
            unsafe {
                SetWindowLongPtrW(dev, GWL_EXSTYLE, orig_ex as isize);
                SetWindowLongPtrW(dev, GWL_STYLE, orig_style as isize);
                SetWindowPos(
                    dev,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                DestroyWindow(frame);
                ShowWindow(dev, SW_SHOW);
            }
            return Err("SetParent failed".into());
        }
        place_dev_inside(dev, &insets, geom.w, geom.h);
        // Bring the frame above the shell webview (child windows created
        // cross-process can land at the bottom of the sibling z-order).
        unsafe { SetWindowPos(frame, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        // Watch the DevTools window's process for its destruction so a close
        // started inside DevTools still restores the page layout.
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(dev, &mut pid) };
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_DESTROY,
                EVENT_OBJECT_DESTROY,
                std::ptr::null_mut(),
                Some(on_destroy_event),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        HOOK_SHELL.with(|s| *s.borrow_mut() = Some(shell.clone()));
        STATE.with(|s| {
            *s.borrow_mut() = State::Docked(Panel {
                label: label.to_string(),
                main,
                dev,
                frame,
                insets,
                scale,
                orig_style,
                orig_ex,
                orig_rect,
                hook,
            })
        });
        // Publish the dock before applying layout: `bounds_for` shrinks the
        // page webview by the panel height computed from this ratio.
        shell.set_devtools_dock(Some(DockInfo { ratio: DOCK_RATIO }));
        focus_window(dev);
        crate::browser::apply_layout(shell);
        Ok(())
    }

    /// Main-thread step once the poll thread found a DevTools window.
    fn attach(shell: &Shell, ms: &mut MainState, label: &str, dev: Hwnd, seq: u64) {
        let pending = STATE.with(|s| match &*s.borrow() {
            State::Pending { seq: sq, mode, cancelled, .. } if *sq == seq => {
                Some((*mode, *cancelled))
            }
            _ => None,
        });
        let Some((mode, cancelled)) = pending else {
            // Superseded (the state moved on while the window was being
            // created). Opens are serialized, so this window can only be ours.
            if unsafe { IsWindow(dev) } != 0 {
                unsafe { PostMessageW(dev, WM_CLOSE, 0, 0) };
            }
            return;
        };
        // Cancelled (tab switched / closed) or the tab is gone: close the
        // window we made and stop.
        if cancelled || ms.webviews.get(label).is_none() || unsafe { IsWindow(dev) } == 0 {
            if unsafe { IsWindow(dev) } != 0 {
                unsafe { PostMessageW(dev, WM_CLOSE, 0, 0) };
            }
            STATE.with(|s| {
                let mut b = s.borrow_mut();
                if matches!(&*b, State::Pending { seq: sq, .. } if *sq == seq) {
                    *b = State::Idle;
                }
            });
            return;
        }
        match mode {
            Mode::Native => {
                STATE.with(|s| {
                    *s.borrow_mut() = State::Native {
                        label: label.to_string(),
                        dev,
                    }
                });
            }
            Mode::Dock => {
                if let Err(e) = dock(shell, ms, label, dev) {
                    // `dock` restored the window to WebView2's own top-level
                    // style: keep tracking it so toggles / tab switches still
                    // close only our window.
                    eprintln!("pinea: DevTools 内嵌失败（{e}），退回 WebView2 独立窗口");
                    STATE.with(|s| {
                        let mut b = s.borrow_mut();
                        if matches!(&*b, State::Pending { seq: sq, .. } if *sq == seq) {
                            *b = State::Native {
                                label: label.to_string(),
                                dev,
                            };
                        }
                    });
                    shell.set_devtools_dock(None);
                    emit_bar(shell, None);
                    crate::browser::apply_layout(shell);
                }
            }
        }
    }

    /// Whether a window Pinea opened (docked or native) for `label` is alive.
    fn live_dev_for(label: &str) -> Option<Hwnd> {
        STATE.with(|s| match &*s.borrow() {
            State::Docked(p) if p.label == label && unsafe { IsWindow(p.dev) } != 0 => Some(p.dev),
            State::Native { label: l, dev } if l == label && unsafe { IsWindow(*dev) } != 0 => {
                Some(*dev)
            }
            _ => None,
        })
    }

    /// True while an `open` is waiting for its DevTools window to appear.
    fn is_pending() -> bool {
        STATE.with(|s| matches!(&*s.borrow(), State::Pending { .. }))
    }

    /// Drop a tracked native window that was closed from the inside (its own
    /// close button / Ctrl+W) so the state does not keep a dead handle.
    fn clear_dead_native() {
        STATE.with(|s| {
            let mut b = s.borrow_mut();
            if matches!(&*b, State::Native { dev, .. } if unsafe { IsWindow(*dev) } == 0) {
                *b = State::Idle;
            }
        });
    }

    /// Open the inspector for `label` (main thread): docked panel for a page
    /// webview, WebView2's own window for the shell UI.
    pub fn open(shell: &Shell, ms: &mut MainState, label: &str) {
        clear_dead_native();
        if let Some(dev) = live_dev_for(label) {
            focus_window(dev);
            return;
        }
        // Already waiting for this tab's DevTools window to appear.
        if STATE.with(|s| matches!(&*s.borrow(), State::Pending { label: l, .. } if l == label)) {
            return;
        }
        // Only one DevTools window may be in flight: two windows created in
        // the same msedgewebview2 process look identical (same class/title),
        // so a second attempt could grab — and close — the first one's.
        if is_pending() {
            defer_open(shell, label);
            return;
        }

        let Some(main) = ms
            .window
            .as_ref()
            .map(|w| w.hwnd() as Hwnd)
            .filter(|h| !h.is_null())
        else {
            // No main window to dock into / track against: let the engine open
            // its own window and leave it alone.
            if let Some(wv) = ms.webviews.get(label) {
                wv.open_devtools();
            }
            return;
        };
        let _ = main;
        if ms.webviews.get(label).is_none() {
            return;
        }

        // A panel (or native window) for another tab must not stay around.
        close_any(shell, true);
        begin(shell, ms, label, mode_for(label));
    }

    /// The shell UI webview ("main") fills the whole window (sidebar + top bar
    /// + start page): there is no page content area to dock into, so its
    /// inspector keeps WebView2's separate window.
    fn mode_for(label: &str) -> Mode {
        if label == "main" {
            Mode::Native
        } else {
            Mode::Dock
        }
    }

    /// Run `open` again as soon as the in-flight attempt settles (see
    /// `open`'s "one window in flight" rule).
    fn defer_open(shell: &Shell, label: &str) {
        const SETTLE_TIMEOUT: Duration = Duration::from_millis(4500);
        let shell = shell.clone();
        let label = label.to_string();
        std::thread::spawn(move || {
            let deadline = Instant::now() + SETTLE_TIMEOUT;
            while Instant::now() < deadline {
                if shell.run_on_main_sync(|_ms| !is_pending()).unwrap_or(true) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            let s = shell.clone();
            shell.run_on_main(move |ms| open(&s, ms, &label));
        });
    }

    /// Issue `open_devtools` and start watching for the window it creates.
    fn begin(shell: &Shell, ms: &mut MainState, label: &str, mode: Mode) {
        const OPEN_TIMEOUT: Duration = Duration::from_millis(4000);
        let seq = next_seq();
        let pre = snapshot_devtools_windows();
        STATE.with(|s| {
            *s.borrow_mut() = State::Pending {
                label: label.to_string(),
                seq,
                mode,
                cancelled: false,
            }
        });
        match ms.webviews.get(label) {
            Some(wv) => wv.open_devtools(),
            None => {
                STATE.with(|s| *s.borrow_mut() = State::Idle);
                return;
            }
        }

        let shell = shell.clone();
        let label = label.to_string();
        std::thread::spawn(move || {
            let deadline = Instant::now() + OPEN_TIMEOUT;
            loop {
                if let Some(hwnd) = find_new_devtools(&pre) {
                    let s = shell.clone();
                    let l = label.clone();
                    let hwnd = hwnd as isize;
                    shell.run_on_main(move |ms| attach(&s, ms, &l, hwnd as Hwnd, seq));
                    return;
                }
                if Instant::now() >= deadline {
                    shell.run_on_main(move |_ms| {
                        STATE.with(|s| {
                            let mut b = s.borrow_mut();
                            if matches!(&*b, State::Pending { seq: sq, .. } if *sq == seq) {
                                *b = State::Idle;
                            }
                        });
                    });
                    eprintln!("pinea: 等待 DevTools 窗口超时，保持 WebView2 默认窗口行为");
                    return;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        });
    }

    fn close_native(dev: Hwnd) {
        if unsafe { IsWindow(dev) } != 0 {
            unsafe { PostMessageW(dev, WM_CLOSE, 0, 0) };
        }
    }

    /// Restore a docked panel to WebView2's native top-level window and keep
    /// tracking it as `State::Native` (the engine owns that window now).
    fn undock_to_native(shell: &Shell, p: Panel) {
        unsafe {
            if !p.hook.is_null() {
                UnhookWinEvent(p.hook);
            }
            ShowWindow(p.dev, SW_HIDE);
            SetParent(p.dev, std::ptr::null_mut());
            SetWindowLongPtrW(p.dev, GWL_EXSTYLE, p.orig_ex as isize);
            SetWindowLongPtrW(p.dev, GWL_STYLE, p.orig_style as isize);
            SetWindowPos(
                p.dev,
                std::ptr::null_mut(),
                p.orig_rect.x,
                p.orig_rect.y,
                p.orig_rect.w,
                p.orig_rect.h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            ShowWindow(p.dev, SW_SHOW);
            if IsWindow(p.frame) != 0 {
                DestroyWindow(p.frame);
            }
            SetForegroundWindow(p.dev);
        }
        HOOK_SHELL.with(|s| *s.borrow_mut() = None);
        shell.set_devtools_dock(None);
        emit_bar(shell, None);
        STATE.with(|s| {
            *s.borrow_mut() = State::Native {
                label: p.label.clone(),
                dev: p.dev,
            }
        });
        crate::browser::apply_layout(shell);
    }

    /// F12: docked panel -> native window; native window -> docked panel;
    /// neither -> native window. Default entry points (Alt+I / quick-find / menu)
    /// still open the embedded panel, so "embedded by default" is unchanged.
    pub fn toggle_separate(shell: &Shell, ms: &mut MainState, label: &str) {
        clear_dead_native();
        // An in-flight dock attempt would otherwise grab (and close) the
        // window we open natively; ignore this keypress instead of racing it.
        if is_pending() {
            return;
        }
        // The shell UI webview has no page content area to dock into: F12
        // behaves like "open" there (there is nothing to dock back).
        if mode_for(label) == Mode::Native {
            open(shell, ms, label);
            return;
        }
        let is_docked = STATE.with(|s| matches!(&*s.borrow(), State::Docked(p) if p.label == label));
        if is_docked {
            let panel = STATE.with(|s| {
                match std::mem::replace(&mut *s.borrow_mut(), State::Idle) {
                    State::Docked(p) => Some(p),
                    _ => None,
                }
            });
            if let Some(p) = panel {
                undock_to_native(shell, p);
            }
            return;
        }
        if let Some(dev) = live_dev_for(label) {
            // "收回": close the native window, then re-open through the
            // normal docking path once WebView2 has destroyed it (a fresh
            // window must be created; re-parenting the same one leaves a
            // blank compositor surface on WebView2 159).
            close_native(dev);
            STATE.with(|s| *s.borrow_mut() = State::Idle);
            let s = shell.clone();
            let l = label.to_string();
            let dev = dev as isize;
            std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_millis(1500);
                while Instant::now() < deadline && unsafe { IsWindow(dev as Hwnd) } != 0 {
                    std::thread::sleep(Duration::from_millis(40));
                }
                let s2 = s.clone();
                let l2 = l.clone();
                s.run_on_main(move |ms| open(&s2, ms, &l2));
            });
            return;
        }
        // Neither state: open WebView2's own separate window and track it so
        // `is_open` / `close` / tab switches act on exactly this window.
        if ms.webviews.get(label).is_none() {
            return;
        }
        close_any(shell, true);
        begin(shell, ms, label, Mode::Native);
    }

    /// Mark the in-flight `open` as cancelled: its poll thread closes the
    /// window once it appears. The state stays `Pending` until then, so a
    /// newer `open` defers instead of opening a second indistinguishable
    /// window.
    fn cancel_pending() {
        STATE.with(|s| {
            if let State::Pending { cancelled, .. } = &mut *s.borrow_mut() {
                *cancelled = true;
            }
        });
    }

    /// Close whatever panel / native window / pending open this app tracks
    /// (main thread). Windows opened by the engine alone are left alone.
    fn close_any(shell: &Shell, apply: bool) {
        if is_pending() {
            // An in-flight open is the only tracked thing right now; it closes
            // its own window on arrival.
            cancel_pending();
            return;
        }
        let state = STATE.with(|s| std::mem::replace(&mut *s.borrow_mut(), State::Idle));
        match state {
            State::Docked(p) => {
                teardown(&p);
                shell.set_devtools_dock(None);
                if apply {
                    crate::browser::apply_layout(shell);
                }
            }
            State::Native { dev, .. } => close_native(dev),
            _ => {}
        }
        emit_bar(shell, None);
    }

    /// Close whatever docked panel / native window / pending open exists and
    /// forget it (main window close / app exit; no layout work).
    pub(super) fn shutdown() {
        next_seq();
        let state = STATE.with(|s| std::mem::replace(&mut *s.borrow_mut(), State::Idle));
        match state {
            State::Docked(p) => teardown(&p),
            State::Native { dev, .. } => close_native(dev),
            _ => {}
        }
    }

    /// Close the inspector for `label` (main thread). Returns true if a
    /// docked panel, tracked native window or in-flight open was closed.
    pub(super) fn close(shell: &Shell, label: &str, apply: bool) -> bool {
        clear_dead_native();
        enum Action {
            None,
            CancelPending,
            ClosePanel,
            CloseNative(Hwnd),
        }
        let action = STATE.with(|s| match &*s.borrow() {
            State::Pending { label: l, .. } if l == label => Action::CancelPending,
            State::Docked(p) if p.label == label => Action::ClosePanel,
            State::Native { label: l, dev } if l == label => Action::CloseNative(*dev),
            _ => Action::None,
        });
        match action {
            // Nothing tracked for this label: never touch a DevTools window
            // another instance / popup / the shell UI opened.
            Action::None => false,
            Action::CancelPending => {
                cancel_pending();
                true
            }
            Action::ClosePanel => {
                next_seq();
                let panel = STATE.with(|s| match std::mem::replace(&mut *s.borrow_mut(), State::Idle) {
                    State::Docked(p) => Some(p),
                    _ => None,
                });
                if let Some(p) = panel {
                    teardown(&p);
                }
                shell.set_devtools_dock(None);
                emit_bar(shell, None);
                if apply {
                    crate::browser::apply_layout(shell);
                }
                true
            }
            Action::CloseNative(dev) => {
                STATE.with(|s| *s.borrow_mut() = State::Idle);
                // The page was never shrunk for a native window: no layout.
                close_native(dev);
                emit_bar(shell, None);
                true
            }
        }
    }

    /// Whether the inspector for `label` is open (docked panel, tracked
    /// native window, or an open in flight).
    pub(super) fn is_open(label: &str) -> bool {
        clear_dead_native();
        STATE.with(|s| match &*s.borrow() {
            State::Pending { label: l, .. } => l == label,
            State::Docked(p) => p.label == label && unsafe { IsWindow(p.dev) } != 0,
            State::Native { label: l, dev } => l == label && unsafe { IsWindow(*dev) } != 0,
            State::Idle => false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_height_quantizes_through_physical_pixels() {
        // 125% scale, 852 logical px content: 1065 physical → 45% = 479 px → 383.2 logical.
        let h = dock_height(852.0, 1.25, DOCK_RATIO);
        assert!((h - 479.0 / 1.25).abs() < 1e-9, "got {h}");
        // 100% scale: 800 → 360 logical.
        assert!((dock_height(800.0, 1.0, DOCK_RATIO) - 360.0).abs() < 1e-9);
        // Non-positive content / scale edge cases stay finite.
        assert_eq!(dock_height(0.0, 0.0, DOCK_RATIO), 0.0);
        assert_eq!(dock_height(f64::NAN.max(0.0), 1.0, DOCK_RATIO), 0.0);
    }
}
