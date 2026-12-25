mod browser;
mod chrome_import;
mod ctxmenu;
mod db;
#[cfg(debug_assertions)]
mod e2e;
mod engine;
mod gc;
mod inject;
mod perm;
mod shell;
mod shortcuts;
mod update;

use browser::{
    activate_tab_internal, close_tab_internal, go_back_internal, go_forward_internal,
    new_tab_internal, reload_hard_internal, reload_internal, set_sidebar_internal, zoom_internal,
    zoom_shell_internal, Core,
};
use rusqlite::params;
use shell::Shell;

fn active_id(shell: &Shell) -> Option<String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    core.active_id()
}

fn workspace_tab_ids(core: &Core) -> Vec<String> {
    if core.in_incognito() {
        return core.incognito_tab_ids();
    }
    let ws = core.workspace.clone();
    let mut stmt = core
        .db
        .prepare("SELECT id FROM nodes WHERE workspace_id = ?1 AND state != 'archived' AND kind != 'folder' ORDER BY created_at ASC")
        .unwrap();
    stmt.query_map(params![ws], |r| r.get(0))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect()
}

pub(crate) fn cycle_tab(shell: &Shell, dir: i32) {
    let (ids, active): (Vec<String>, Option<String>) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        (workspace_tab_ids(&core), core.active_id())
    };
    if ids.is_empty() {
        return;
    }
    let idx = active.and_then(|a| ids.iter().position(|x| *x == a));
    let next = match idx {
        Some(i) => (i as i32 + dir).rem_euclid(ids.len() as i32) as usize,
        None => 0,
    };
    let _ = activate_tab_internal(shell, &ids[next]);
}

pub(crate) fn activate_tab_index(shell: &Shell, idx: usize) {
    let ids: Vec<String> = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        workspace_tab_ids(&core)
    };
    if let Some(id) = ids.get(idx) {
        let _ = activate_tab_internal(shell, id);
    }
}

/// Resolve the webview to inspect: an explicit tab, the active tab, or the shell UI.
fn devtools_label(shell: &Shell, tab_id: Option<&str>) -> String {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let id = match tab_id {
        Some(t) => Some(t.to_string()),
        None => core.active_id(),
    };
    id.and_then(|i| core.tabs.get(&i).and_then(|r| r.label.clone()))
        .unwrap_or_else(|| "main".to_string())
}

/// Show Web Inspector (embedded in the window).
///
/// macOS: WKWebView's inspector docks inside the tab webview itself (an
/// embedded split view, like Edge's docked DevTools) — `_inspector show` is
/// WKInspector's dock request, while `detach` would move it into a separate
/// window, which is what we no longer want. Docking may make WebKit reset the
/// inspected child webview's frame to the full window, so the loop below
/// re-applies Pinea's layout while the docked inspector settles.
/// NOTE: the docked macOS path is not verified on real Mac hardware (this
/// change was verified on Windows only); if WebKit misbehaves there, adding
/// `detach` back before `showConsole`/after the visibility check restores the
/// previous separate-window behavior.
///
/// Windows/Linux: `shell.open_devtools` — on Windows `shell::devtools`
/// re-parents WebView2's DevTools window into the main window as a docked
/// panel below the page (Edge-style); Linux keeps WebKitGTK's inspector window.
fn show_devtools(shell: &Shell, label: &str, console: bool) {
    #[cfg(target_os = "macos")]
    {
        use wry::WebViewExtMacOS;
        // SAFETY: only called on the main thread (with_webview_sync), on a
        // live WKWebView (which is an NSView); ObjC calls match the private
        // WKInspector interface.
        let _ = shell.with_webview_sync(label, |wv| unsafe {
            let view = wv.webview();
            let obj = &*view as *const _ as *mut objc2::runtime::AnyObject;
            if obj.is_null() {
                return;
            }
            let inspector: *mut objc2::runtime::AnyObject = objc2::msg_send![obj, _inspector];
            if inspector.is_null() {
                return;
            }
            let _: () = objc2::msg_send![inspector, show];
        });
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let shown_console = Arc::new(AtomicBool::new(false));
        let s = shell.clone();
        let label = label.to_string();
        std::thread::spawn(move || {
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(120));
                let console_sent = shown_console.clone();
                let l = label.clone();
                let r = s.with_webview_sync(&l, move |wv| unsafe {
                    let view = wv.webview();
                    let obj = &*view as *const _ as *mut objc2::runtime::AnyObject;
                    if obj.is_null() {
                        return true;
                    }
                    let inspector: *mut objc2::runtime::AnyObject =
                        objc2::msg_send![obj, _inspector];
                    if inspector.is_null() {
                        return true;
                    }
                    let visible: bool = objc2::msg_send![inspector, isVisible];
                    if !visible {
                        return true;
                    }
                    if console && !console_sent.swap(true, Ordering::Relaxed) {
                        let _: () = objc2::msg_send![inspector, showConsole];
                    }
                    // Keep the inspector docked inside the tab webview (no
                    // `detach`): it stays embedded in the page area.
                    true
                });
                match r {
                    Some(true) => {
                        // Docking temporarily resets the child webview frame;
                        // put it back.
                        crate::browser::apply_layout(&s);
                    }
                    Some(false) => {}
                    // Tab webview is gone: stop retrying.
                    None => break,
                }
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = console;
        shell.open_devtools(label);
    }
}

/// Show Web Inspector for a tab (used by the page context menu "检查元素").
pub(crate) fn open_devtools(shell: &Shell, tab_id: Option<&str>) {
    let label = devtools_label(shell, tab_id);
    show_devtools(shell, &label, false);
}

/// Show Web Inspector focused on the Console panel.
pub(crate) fn open_console(shell: &Shell, tab_id: Option<&str>) {
    let label = devtools_label(shell, tab_id);
    show_devtools(shell, &label, true);
}

/// Toggle Web Inspector for the active tab (or the shell UI when no tab is active).
pub(crate) fn toggle_devtools(shell: &Shell, tab_id: Option<&str>) {
    let label = devtools_label(shell, tab_id);
    if shell.is_devtools_open(&label) {
        shell.close_devtools(&label);
        return;
    }
    show_devtools(shell, &label, false);
}

/// Dispatch the same action ids used by native menu items, invoked from the
/// shell UI / injected page key handler on platforms without a native key monitor.
pub(crate) fn handle_menu(shell: &Shell, id: &str) {
    if let Some(action) = id.strip_prefix("pctx:") {
        let ctx = {
            let st = shell.state();
            let mut core = st.0.lock().unwrap();
            core.pending_ctx.take()
        };
        if let Some(ctx) = ctx {
            ctxmenu::handle_action(shell, action, ctx);
        }
        return;
    }
    if let Some(n) = id.strip_prefix("tab_").and_then(|s| s.parse::<usize>().ok()) {
        if (1..=9).contains(&n) {
            activate_tab_index(shell, n - 1);
        }
        return;
    }
    match id {
        "new_tab" => {
            let _ = new_tab_internal(shell);
        }
        "new_incognito" => {
            let _ = browser::enter_incognito_internal(shell, None);
        }
        "close_tab" => {
            if let Some(a) = active_id(shell) {
                let _ = close_tab_internal(shell, &a, false);
            }
        }
        "reopen_closed" => {
            let _ = browser::reopen_closed_internal(shell);
        }
        "bookmark" => {
            if let Some(a) = active_id(shell) {
                let _ = browser::toggle_retained_internal(shell, &a);
            } else {
                browser::emit_toast(shell, "info", "没有打开的页面", "先打开一个页面再收藏。");
            }
        }
        "focus_address" => {
            shell.emit("ui-command", "focus-address");
        }
        "palette" => {
            shell.emit("ui-command", "palette");
        }
        "find" => {
            shell.emit("ui-command", "find");
        }
        "budget" => {
            shell.emit("ui-command", "budget");
        }
        "downloads" => {
            shell.emit("ui-command", "downloads");
        }
        "history" => {
            shell.emit("ui-command", "history");
        }
        "toggle_sidebar" => {
            let collapsed = {
                let st = shell.state();
                let core = st.0.lock().unwrap();
                core.sidebar_collapsed()
            };
            let _ = set_sidebar_internal(shell, !collapsed);
        }
        "back" => {
            if let Some(a) = active_id(shell) {
                let _ = go_back_internal(shell, &a);
            }
        }
        "forward" => {
            if let Some(a) = active_id(shell) {
                let _ = go_forward_internal(shell, &a);
            }
        }
        "reload" => {
            if let Some(a) = active_id(shell) {
                let _ = reload_internal(shell, &a);
            }
        }
        "hard_reload" => {
            if let Some(a) = active_id(shell) {
                let _ = reload_hard_internal(shell, &a);
            }
        }
        "print" => {
            if let Some(a) = active_id(shell) {
                browser::print_tab(shell, &a);
            }
        }
        "zoom_in" | "zoom_out" | "zoom_reset" => {
            let delta = match id {
                "zoom_in" => 0.1,
                "zoom_out" => -0.1,
                _ => 0.0,
            };
            if let Some(a) = active_id(shell) {
                let cur = {
                    let st = shell.state();
                    let core = st.0.lock().unwrap();
                    core.tab_zoom(&a)
                };
                let target = if delta == 0.0 { 1.0 } else { cur + delta };
                let _ = zoom_internal(shell, &a, target);
            } else {
                // No tab open: the visible surface is the shell/start page.
                let _ = zoom_shell_internal(shell, delta);
            }
        }
        "next_tab" => cycle_tab(shell, 1),
        "prev_tab" => cycle_tab(shell, -1),
        "toggle_fullscreen" => shell::window::toggle_fullscreen(shell),
        "toggle_devtools" => {
            toggle_devtools(shell, None);
        }
        "show_console" => {
            open_console(shell, None);
        }
        // F12: WebView2's own F12 / Ctrl+Shift+I are disabled by
        // `with_browser_accelerator_keys(false)`, so the shared shortcut
        // table routes F12 here to pop DevTools out (or dock it back).
        "devtools_separate" => {
            let label = devtools_label(shell, None);
            shell.toggle_devtools_separate(&label);
        }
        _ => {}
    }
}

pub fn run() {
    shell::run();
}
