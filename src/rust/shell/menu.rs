//! Native application menu (macOS only) built with muda.
//!
//! On Windows/Linux there is no native menu bar (a browser UI should not show
//! one); those platforms get the same actions through shortcuts.js and the
//! in-app UI. Item ids match the action ids handled by `crate::handle_menu`.

#[cfg(target_os = "macos")]
pub fn build_app_menu() -> Option<muda::Menu> {
    use muda::accelerator::Accelerator;
    use muda::{Menu, MenuItem, PredefinedMenuItem, Submenu};

    let item = |id: &str, text: &str, accel: Option<&str>| -> MenuItem {
        let accel = accel.and_then(|a| a.parse::<Accelerator>().ok());
        MenuItem::with_id(id.to_string(), text, true, accel)
    };

    let app_menu = Submenu::new("松针 Pinea", true);
    let _ = app_menu.append_items(&[
        &PredefinedMenuItem::about(None, None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::services(None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::hide(None),
        &PredefinedMenuItem::hide_others(None),
        &PredefinedMenuItem::show_all(None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::quit(None),
    ]);

    // Accelerator-backed tab switching so Cmd+1..9 also works while focus is
    // inside a page webview (shortcuts.rs handles it as well).
    let tab_switch_items: Vec<MenuItem> = (1..=9)
        .map(|i| item(&format!("tab_{i}"), &format!("标签 {i}"), Some(&format!("CmdOrCtrl+{i}"))))
        .collect();
    let tab_switch_refs: Vec<&dyn muda::IsMenuItem> = tab_switch_items
        .iter()
        .map(|it| it as &dyn muda::IsMenuItem)
        .collect();
    let tab_switch = Submenu::with_items("切换到标签", true, &tab_switch_refs).ok()?;

    let tab_menu = Submenu::new("标签", true);
    let _ = tab_menu.append_items(&[
        &item("new_tab", "新建标签页", Some("CmdOrCtrl+T")),
        &item("new_incognito", "打开无痕工作区", Some("CmdOrCtrl+Shift+N")),
        &item("close_tab", "关闭标签页", Some("CmdOrCtrl+W")),
        &item("reopen_closed", "重新打开关闭的标签页", Some("CmdOrCtrl+Shift+T")),
        &tab_switch,
        &PredefinedMenuItem::separator(),
        &item("bookmark", "收藏当前标签", Some("CmdOrCtrl+D")),
        &PredefinedMenuItem::separator(),
        &item("focus_address", "聚焦地址栏", Some("CmdOrCtrl+L")),
        &item("quick_find", "快速查找", Some("CmdOrCtrl+K")),
        &PredefinedMenuItem::separator(),
        &item("downloads", "下载内容", Some("CmdOrCtrl+J")),
        &item("budget", "资源与预算", Some("CmdOrCtrl+Shift+M")),
        &item("ai", "AI 助手", None),
        &item("ai_panel", "AI 对话面板", Some("CmdOrCtrl+Shift+A")),
        &item("toggle_sidebar", "折叠 / 展开侧栏", Some("CmdOrCtrl+B")),
    ]);

    let edit_menu = Submenu::new("编辑", true);
    let _ = edit_menu.append_items(&[
        &PredefinedMenuItem::undo(None),
        &PredefinedMenuItem::redo(None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::cut(None),
        &PredefinedMenuItem::copy(None),
        &PredefinedMenuItem::paste(None),
        &PredefinedMenuItem::select_all(None),
    ]);

    let nav_menu = Submenu::new("浏览", true);
    let _ = nav_menu.append_items(&[
        &item("back", "后退", Some("CmdOrCtrl+Alt+Left")),
        &item("forward", "前进", Some("CmdOrCtrl+Alt+Right")),
        &item("reload", "重新加载", Some("CmdOrCtrl+R")),
        &item("hard_reload", "强制重新加载", Some("CmdOrCtrl+Shift+R")),
        &PredefinedMenuItem::separator(),
        &item("find", "页内查找", Some("CmdOrCtrl+F")),
        &item("print", "打印…", Some("CmdOrCtrl+P")),
        &PredefinedMenuItem::separator(),
        &item("zoom_in", "放大", Some("CmdOrCtrl++")),
        &item("zoom_out", "缩小", Some("CmdOrCtrl+-")),
        &item("zoom_reset", "实际大小", Some("CmdOrCtrl+0")),
        &PredefinedMenuItem::separator(),
        &item("next_tab", "下一个标签页", Some("Ctrl+Tab")),
        &item("prev_tab", "上一个标签页", Some("Ctrl+Shift+Tab")),
        &PredefinedMenuItem::separator(),
        &item("toggle_devtools", "开发者工具", Some("CmdOrCtrl+Alt+I")),
        &item("show_console", "开发者控制台", Some("CmdOrCtrl+Alt+J")),
    ]);

    let window_menu = Submenu::new("窗口", true);
    let _ = window_menu.append_items(&[
        &PredefinedMenuItem::minimize(None),
        &PredefinedMenuItem::maximize(None),
        &PredefinedMenuItem::separator(),
        &item("toggle_fullscreen", "切换全屏", Some("F11")),
    ]);

    let menu = Menu::with_items(&[
        &app_menu,
        &tab_menu,
        &edit_menu,
        &nav_menu,
        &window_menu,
    ])
    .ok()?;
    #[cfg(target_os = "macos")]
    menu.init_for_nsapp();
    Some(menu)
}

#[cfg(not(target_os = "macos"))]
#[allow(dead_code)]
pub fn build_app_menu() -> Option<muda::Menu> {
    None
}
