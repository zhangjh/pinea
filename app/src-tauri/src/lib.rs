mod browser;
mod db;
#[cfg(debug_assertions)]
mod e2e;
mod gc;
mod inject;

use browser::{
    activate_tab_internal, close_tab_internal, emit_state, go_back_internal, go_forward_internal,
    new_tab_internal, reload_internal, restore_session, set_sidebar_internal, zoom_internal,
    AppState, Core,
};
use rusqlite::params;
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

fn build_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let item = |id: &str, text: &str, accel: Option<&str>| {
        let mut b = MenuItemBuilder::with_id(id, text);
        if let Some(a) = accel {
            b = b.accelerator(a);
        }
        b.build(app)
    };

    let app_menu = SubmenuBuilder::new(app, "栖枝 Qizhi")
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

    let tab_menu = SubmenuBuilder::new(app, "标签")
        .item(&item("new_tab", "新建标签页", Some("CmdOrCtrl+T"))?)
        .item(&item("close_tab", "关闭标签页", Some("CmdOrCtrl+W"))?)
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
        .separator()
        .item(&item("find", "页内查找", Some("CmdOrCtrl+F"))?)
        .separator()
        .item(&item("zoom_in", "放大", Some("CmdOrCtrl++"))?)
        .item(&item("zoom_out", "缩小", Some("CmdOrCtrl+-"))?)
        .item(&item("zoom_reset", "实际大小", Some("CmdOrCtrl+0"))?)
        .separator()
        .item(&item("next_tab", "下一个标签页", Some("Ctrl+Tab"))?)
        .item(&item("prev_tab", "上一个标签页", Some("Ctrl+Shift+Tab"))?)
        .item(&item("toggle_devtools", "开发者工具", Some("CmdOrCtrl+Alt+I"))?)
        .build()?;

    let window_menu = SubmenuBuilder::new(app, "窗口")
        .minimize()
        .maximize()
        .separator()
        .fullscreen()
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

fn cycle_tab(app: &AppHandle, dir: i32) {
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

fn handle_menu(app: &AppHandle, id: &str) {
    match id {
        "new_tab" => {
            let _ = new_tab_internal(app);
        }
        "close_tab" => {
            if let Some(a) = active_id(app) {
                let _ = close_tab_internal(app, &a, false);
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
        "zoom_in" | "zoom_out" | "zoom_reset" => {
            if let Some(a) = active_id(app) {
                let cur = {
                    let st = app.state::<AppState>();
                    let core = st.0.lock().unwrap();
                    db::get_node(&core.db, &a).map(|n| n.zoom).unwrap_or(1.0)
                };
                let target = match id {
                    "zoom_in" => cur + 0.1,
                    "zoom_out" => cur - 0.1,
                    _ => 1.0,
                };
                let _ = zoom_internal(app, &a, target);
            }
        }
        "next_tab" => cycle_tab(app, 1),
        "prev_tab" => cycle_tab(app, -1),
        "toggle_devtools" => {
            let label = {
                let st = app.state::<AppState>();
                let core = st.0.lock().unwrap();
                core.active_id()
                    .and_then(|a| core.tabs.get(&a).and_then(|r| r.label.clone()))
            };
            if let (Some(label), Some(window)) = (label, app.get_window("main")) {
                if let Some(wv) = window.get_webview(&label) {
                    wv.open_devtools();
                }
            }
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
            let conn = db::open(&data_dir.join("qizhi.db")).map_err(std::io::Error::other)?;
            let core = Core::new(conn);
            let initial = core;
            // Session restore: persisted live/warm tabs become cold on launch.
            let _ = initial.db.execute(
                "UPDATE nodes SET state = 'cold' WHERE state IN ('live', 'warm')",
                [],
            );
            app.manage(AppState(std::sync::Mutex::new(initial)));

            let menu = build_menu(&handle)?;
            app.set_menu(menu)?;
            app.on_menu_event(|app, event| {
                handle_menu(app, event.id().as_ref());
            });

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
            browser::zoom_step,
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
            browser::find_in_page,
            browser::clear_find,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Qizhi");
}
