mod browser;
mod ctxmenu;
mod db;
#[cfg(debug_assertions)]
mod e2e;
mod gc;
mod inject;
mod perm;
mod shortcuts;

use browser::{
    activate_tab_internal, close_tab_internal, emit_state, go_back_internal, go_forward_internal,
    new_tab_internal, reload_hard_internal, reload_internal, restore_session, set_sidebar_internal,
    zoom_internal, zoom_shell_internal,
    AppState, Core,
};
use rusqlite::params;
#[cfg(target_os = "macos")]
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

/// Native menu is macOS-only: there it lives in the system menu bar and carries
/// the standard app/edit roles. On Windows/Linux it would render as an in-window
/// menu bar strip above the page, which a browser UI should not have — those
/// platforms get the same actions through shortcuts.js / the in-app UI instead.
#[cfg(target_os = "macos")]
fn build_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let item = |id: &str, text: &str, accel: Option<&str>| {
        let mut b = MenuItemBuilder::with_id(id, text);
        if let Some(a) = accel {
            b = b.accelerator(a);
        }
        b.build(app)
    };

    let app_menu = SubmenuBuilder::new(app, "松针 Pinea")
        .about(None)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;

    // Accelerator-backed tab switching so Ctrl/Cmd+1..9 also works on Windows
    // when focus is inside a page webview (macOS also handles it in shortcuts.rs).
    let mut tab_switch = SubmenuBuilder::new(app, "切换到标签");
    for i in 1..=9 {
        tab_switch = tab_switch.item(&item(
            &format!("tab_{i}"),
            &format!("标签 {i}"),
            Some(&format!("CmdOrCtrl+{i}")),
        )?);
    }

    let tab_menu = SubmenuBuilder::new(app, "标签")
        .item(&item("new_tab", "新建标签页", Some("CmdOrCtrl+T"))?)
        .item(&item("close_tab", "关闭标签页", Some("CmdOrCtrl+W"))?)
        .item(&item("reopen_closed", "重新打开关闭的标签页", Some("CmdOrCtrl+Shift+T"))?)
        .item(&tab_switch.build()?)
        .separator()
        .item(&item("bookmark", "收藏当前标签", Some("CmdOrCtrl+D"))?)
        .separator()
        .item(&item("focus_address", "聚焦地址栏", Some("CmdOrCtrl+L"))?)
        .item(&item("palette", "命令面板", Some("CmdOrCtrl+K"))?)
        .separator()
        .item(&item("downloads", "下载内容", Some("CmdOrCtrl+J"))?)
        .item(&item("budget", "资源与预算", Some("CmdOrCtrl+Shift+M"))?)
        .item(&item("toggle_sidebar", "折叠 / 展开侧栏", Some("CmdOrCtrl+B"))?)
        .build()?;

    let edit_menu = SubmenuBuilder::new(app, "编辑")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;

    let nav_menu = SubmenuBuilder::new(app, "浏览")
        .item(&item("back", "后退", Some("CmdOrCtrl+Alt+Left"))?)
        .item(&item("forward", "前进", Some("CmdOrCtrl+Alt+Right"))?)
        .item(&item("reload", "重新加载", Some("CmdOrCtrl+R"))?)
        .item(&item("hard_reload", "强制重新加载", Some("CmdOrCtrl+Shift+R"))?)
        .separator()
        .item(&item("find", "页内查找", Some("CmdOrCtrl+F"))?)
        .item(&item("print", "打印…", Some("CmdOrCtrl+P"))?)
        .separator()
        .item(&item("zoom_in", "放大", Some("CmdOrCtrl++"))?)
        .item(&item("zoom_out", "缩小", Some("CmdOrCtrl+-"))?)
        .item(&item("zoom_reset", "实际大小", Some("CmdOrCtrl+0"))?)
        .separator()
        .item(&item("next_tab", "下一个标签页", Some("Ctrl+Tab"))?)
        .item(&item("prev_tab", "上一个标签页", Some("Ctrl+Shift+Tab"))?)
        .separator()
        .item(&item("toggle_devtools", "开发者工具", Some("CmdOrCtrl+Alt+I"))?)
        .item(&item("show_console", "开发者控制台", Some("CmdOrCtrl+Alt+J"))?)
        .build()?;

    let window_menu = SubmenuBuilder::new(app, "窗口")
        .minimize()
        .maximize()
        .separator()
        .item(&item("toggle_fullscreen", "切换全屏", Some("F11"))?)
        .build()?;

    MenuBuilder::new(app)
        .items(&[&app_menu, &tab_menu, &edit_menu, &nav_menu, &window_menu])
        .build()
}

fn active_id(app: &AppHandle) -> Option<String> {
    let st = app.state::<AppState>();
    let core = st.0.lock().unwrap();
    core.active_id()
}

pub(crate) fn cycle_tab(app: &AppHandle, dir: i32) {
    let (ids, active): (Vec<String>, Option<String>) = {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        let ws = core.workspace.clone();
        let mut stmt = core
            .db
            .prepare("SELECT id FROM nodes WHERE workspace_id = ?1 AND state != 'archived' ORDER BY created_at ASC")
            .unwrap();
        let ids: Vec<String> = stmt
            .query_map(params![ws], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        (ids, core.active_id())
    };
    if ids.is_empty() {
        return;
    }
    let idx = active.and_then(|a| ids.iter().position(|x| *x == a));
    let next = match idx {
        Some(i) => (i as i32 + dir).rem_euclid(ids.len() as i32) as usize,
        None => 0,
    };
    let _ = activate_tab_internal(app, &ids[next]);
}

pub(crate) fn activate_tab_index(app: &AppHandle, idx: usize) {
    let ids: Vec<String> = {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        let ws = core.workspace.clone();
        let mut stmt = core
            .db
            .prepare("SELECT id FROM nodes WHERE workspace_id = ?1 AND state != 'archived' ORDER BY created_at ASC")
            .unwrap();
        let rows = stmt.query_map(params![ws], |r| r.get::<_, String>(0)).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };
    if let Some(id) = ids.get(idx) {
        let _ = activate_tab_internal(app, id);
    }
}

/// Resolve the webview to inspect: an explicit tab, the active tab, or the shell UI.
fn devtools_label(app: &AppHandle, tab_id: Option<&str>) -> String {
    let st = app.state::<AppState>();
    let core = st.0.lock().unwrap();
    let id = match tab_id {
        Some(t) => Some(t.to_string()),
        None => core.active_id(),
    };
    id.and_then(|i| core.tabs.get(&i).and_then(|r| r.label.clone()))
        .unwrap_or_else(|| "main".to_string())
}

/// Show Web Inspector and (on macOS) detach it into its own window.
///
/// WKInspector docks by default, and docking resets the inspected child webview's
/// frame to the full window, which would cover our sidebar and topbar. `detach`
/// only works after the frontend page exists and is visible, so retry briefly on
/// the main thread until it lands, then stop.
fn show_devtools(app: &AppHandle, label: &str, console: bool) {
    #[cfg(target_os = "macos")]
    {
        let Some(wv) = app.get_webview(label) else {
            return;
        };
        let _ = wv.with_webview(|pw| unsafe {
            let obj = pw.inner() as *mut objc2::runtime::AnyObject;
            if obj.is_null() {
                return;
            }
            let inspector: *mut objc2::runtime::AnyObject =
                objc2::msg_send![obj, _inspector];
            if inspector.is_null() {
                return;
            }
            let _: () = objc2::msg_send![inspector, show];
        });
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let shown_console = Arc::new(AtomicBool::new(false));
        let app = app.clone();
        let label = label.to_string();
        std::thread::spawn(move || {
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(120));
                let app2 = app.clone();
                let label2 = label.clone();
                let console_sent = shown_console.clone();
                let _ = app.run_on_main_thread(move || {
                    let Some(wv) = app2.get_webview(&label2) else {
                        return;
                    };
                    let _ = wv.with_webview(move |pw| unsafe {
                        let obj = pw.inner() as *mut objc2::runtime::AnyObject;
                        if obj.is_null() {
                            return;
                        }
                        let inspector: *mut objc2::runtime::AnyObject =
                            objc2::msg_send![obj, _inspector];
                        if inspector.is_null() {
                            return;
                        }
                        let visible: bool = objc2::msg_send![inspector, isVisible];
                        if !visible {
                            return;
                        }
                        if console && !console_sent.swap(true, Ordering::Relaxed) {
                            let _: () = objc2::msg_send![inspector, showConsole];
                        }
                        let _: () = objc2::msg_send![inspector, detach];
                    });
                    // Docking temporarily resets the child webview frame; put it back.
                    crate::browser::apply_layout(&app2);
                });
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = console;
        if let Some(wv) = app.get_webview(label) {
            wv.open_devtools();
        }
    }
}

/// Show Web Inspector for a tab (used by the page context menu "检查元素").
pub(crate) fn open_devtools(app: &AppHandle, tab_id: Option<&str>) {
    let label = devtools_label(app, tab_id);
    show_devtools(app, &label, false);
}

/// Show Web Inspector focused on the Console panel.
pub(crate) fn open_console(app: &AppHandle, tab_id: Option<&str>) {
    let label = devtools_label(app, tab_id);
    show_devtools(app, &label, true);
}

/// Toggle Web Inspector for the active tab (or the shell UI when no tab is active).
pub(crate) fn toggle_devtools(app: &AppHandle, tab_id: Option<&str>) {
    let label = devtools_label(app, tab_id);
    if let Some(wv) = app.get_webview(&label) {
        if wv.is_devtools_open() {
            wv.close_devtools();
            return;
        }
    }
    show_devtools(app, &label, false);
}

/// Dispatch the same action ids used by native menu items, invoked from the
/// shell UI / injected page key handler on platforms without a native key monitor.
#[tauri::command]
fn menu_action(app: AppHandle, id: String) {
    handle_menu(&app, &id);
}

/// Window commands driven by the shell's own chrome: on Windows/Linux the
/// native title bar is hidden (see tauri.windows.conf.json), and on macOS the
/// content is drawn under the title bar, so dragging from the shell's bars and
/// the custom min/max/close buttons all route through here.
#[tauri::command]
fn window_ctl(app: AppHandle, action: String) {
    let Some(window) = app.get_window("main") else {
        return;
    };
    match action.as_str() {
        "drag" => {
            #[cfg(target_os = "windows")]
            {
                // A maximized window has to be restored before the caption drag
                // can start, and that has to wait for real pointer movement, so
                // this runs on its own thread.
                std::thread::spawn(move || {
                    if is_zoomed(&window) && !restore_for_drag(&window) {
                        return;
                    }
                    let _ = window.start_dragging();
                });
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = window.start_dragging();
            }
        }
        "minimize" => {
            let _ = window.minimize();
        }
        "toggle_maximize" => {
            let zoomed = {
                #[cfg(target_os = "windows")]
                {
                    is_zoomed(&window)
                }
                #[cfg(not(target_os = "windows"))]
                {
                    window.is_maximized().unwrap_or(false)
                }
            };
            if zoomed {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
        }
        "close" => {
            let _ = window.close();
        }
        _ => {}
    }
}

/// Read the maximized state from Windows itself: a drag can restore the window
/// behind tao's back, so its cached flag is not trustworthy here.
#[cfg(target_os = "windows")]
fn is_zoomed(window: &tauri::Window) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed;
    match window.hwnd() {
        Ok(hwnd) => unsafe { IsZoomed(hwnd.0) != 0 },
        Err(_) => false,
    }
}

/// Restore a maximized window under the cursor so a caption drag can start.
///
/// Waits for real pointer movement first: a plain click on the bar must not
/// unmaximize the window. Returns false when the button was released without a
/// drag, true once the window is restored and ready to be dragged.
#[cfg(target_os = "windows")]
fn restore_for_drag(window: &tauri::Window) -> bool {
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowRect, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOSIZE,
        SWP_NOZORDER, SW_RESTORE,
    };

    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    let hwnd = hwnd.0;

    let cursor = || {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        pt
    };
    let button_down = || unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 };

    let start = cursor();
    let mut pt;
    loop {
        std::thread::sleep(Duration::from_millis(16));
        if !button_down() {
            return false;
        }
        pt = cursor();
        if (pt.x - start.x).abs() + (pt.y - start.y).abs() > 3 {
            break;
        }
    }

    unsafe {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let _ = GetWindowRect(hwnd, &mut r);
        let width = (r.right - r.left).max(1);
        let ratio = ((start.x - r.left) as f64 / width as f64).clamp(0.0, 1.0);
        let offset_y = start.y - r.top;
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let mut nr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let _ = GetWindowRect(hwnd, &mut nr);
        let nx = pt.x - (nr.right - nr.left) * ratio as i32;
        let ny = pt.y - offset_y;
        let _ = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            nx,
            ny,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }

    // Restored behind tao's back; clear its cached maximized flag. Queued ahead
    // of the drag request below, which goes through the same event loop queue.
    let _ = window.unmaximize();
    true
}

pub(crate) fn handle_menu(app: &AppHandle, id: &str) {
    if let Some(action) = id.strip_prefix("pctx:") {
        let ctx = {
            let st = app.state::<AppState>();
            let mut core = st.0.lock().unwrap();
            core.pending_ctx.take()
        };
        if let Some(ctx) = ctx {
            ctxmenu::handle_action(app, action, ctx);
        }
        return;
    }
    if let Some(n) = id.strip_prefix("tab_").and_then(|s| s.parse::<usize>().ok()) {
        if (1..=9).contains(&n) {
            activate_tab_index(app, n - 1);
        }
        return;
    }
    match id {
        "new_tab" => {
            let _ = new_tab_internal(app);
        }
        "close_tab" => {
            if let Some(a) = active_id(app) {
                let _ = close_tab_internal(app, &a, false);
            }
        }
        "reopen_closed" => {
            let _ = browser::reopen_closed_internal(app);
        }
        "bookmark" => {
            if let Some(a) = active_id(app) {
                let _ = browser::toggle_retained_internal(app, &a);
            } else {
                browser::emit_toast(app, "info", "没有打开的页面", "先打开一个页面再收藏。");
            }
        }
        "focus_address" => {
            let _ = app.emit("ui-command", "focus-address");
        }
        "palette" => {
            let _ = app.emit("ui-command", "palette");
        }
        "find" => {
            let _ = app.emit("ui-command", "find");
        }
        "budget" => {
            let _ = app.emit("ui-command", "budget");
        }
        "downloads" => {
            let _ = app.emit("ui-command", "downloads");
        }
        "history" => {
            let _ = app.emit("ui-command", "history");
        }
        "toggle_sidebar" => {
            let collapsed = {
                let st = app.state::<AppState>();
                let core = st.0.lock().unwrap();
                core.sidebar_collapsed()
            };
            let _ = set_sidebar_internal(app, !collapsed);
        }
        "back" => {
            if let Some(a) = active_id(app) {
                let _ = go_back_internal(app, &a);
            }
        }
        "forward" => {
            if let Some(a) = active_id(app) {
                let _ = go_forward_internal(app, &a);
            }
        }
        "reload" => {
            if let Some(a) = active_id(app) {
                let _ = reload_internal(app, &a);
            }
        }
        "hard_reload" => {
            if let Some(a) = active_id(app) {
                let _ = reload_hard_internal(app, &a);
            }
        }
        "print" => {
            if let Some(a) = active_id(app) {
                browser::print_tab(app, &a);
            }
        }
        "zoom_in" | "zoom_out" | "zoom_reset" => {
            let delta = match id {
                "zoom_in" => 0.1,
                "zoom_out" => -0.1,
                _ => 0.0,
            };
            if let Some(a) = active_id(app) {
                let cur = {
                    let st = app.state::<AppState>();
                    let core = st.0.lock().unwrap();
                    db::get_node(&core.db, &a).map(|n| n.zoom).unwrap_or(1.0)
                };
                let target = if delta == 0.0 { 1.0 } else { cur + delta };
                let _ = zoom_internal(app, &a, target);
            } else {
                // No tab open: the visible surface is the shell/start page.
                let _ = zoom_shell_internal(app, delta);
            }
        }
        "next_tab" => cycle_tab(app, 1),
        "prev_tab" => cycle_tab(app, -1),
        "toggle_fullscreen" => shortcuts::toggle_fullscreen(app),
        "toggle_devtools" => {
            toggle_devtools(app, None);
        }
        "show_console" => {
            open_console(app, None);
        }
        _ => {}
    }
}

pub fn run() {
    gc::capture_baseline();
    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let conn = db::open(&data_dir.join("pinea.db")).map_err(std::io::Error::other)?;
            let core = Core::new(conn);
            let initial = core;
            // Session restore: persisted live/warm tabs become cold on launch.
            let _ = initial.db.execute(
                "UPDATE nodes SET state = 'cold' WHERE state IN ('live', 'warm')",
                [],
            );
            app.manage(AppState(std::sync::Mutex::new(initial)));

            #[cfg(target_os = "macos")]
            {
                let menu = build_menu(&handle)?;
                app.set_menu(menu)?;
            }
            app.on_menu_event(|app, event| {
                handle_menu(app, event.id().as_ref());
            });
            shortcuts::install(&handle);

            if let Some(window) = app.get_window("main") {
                let win = window.clone();
                let h = handle.clone();
                window.on_window_event(move |event| {
                    if let WindowEvent::Resized(_) = event {
                        browser::apply_layout(&h);
                    }
                    let _ = &win;
                });
            }

            gc::spawn_gc(handle.clone());
            restore_session(&handle);
            let _ = emit_state(&handle);
            #[cfg(debug_assertions)]
            e2e::maybe_spawn(handle.clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            browser::get_snapshot,
            browser::open_url,
            browser::navigate,
            browser::new_tab,
            browser::activate_tab,
            browser::close_tab,
            browser::delete_node,
            browser::cold_tab,
            browser::go_back,
            browser::go_forward,
            browser::reload,
            browser::reload_hard,
            browser::toggle_devtools,
            browser::open_console,
            browser::zoom_step,
            browser::zoom_shell,
            browser::sync_shell_zoom,
            browser::toggle_pin,
            browser::toggle_retained,
            browser::create_group,
            browser::rename_group,
            browser::delete_group,
            browser::toggle_group,
            browser::archive_group,
            browser::cold_group,
            browser::move_tab,
            browser::restore_archived,
            browser::open_archived,
            browser::create_workspace,
            browser::switch_workspace,
            browser::rename_workspace,
            browser::delete_workspace,
            browser::update_settings,
            browser::add_whitelist,
            browser::remove_whitelist,
            browser::set_sidebar,
            browser::set_overlay,
            browser::search,
            browser::history_list,
            browser::history_delete,
            browser::history_clear,
            browser::restore_closed,
            browser::find_in_page,
            browser::clear_find,
            perm::answer_permission,
            menu_action,
            window_ctl,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Pinea");
}
