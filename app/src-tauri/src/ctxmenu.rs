use crate::browser::{self, AppState, PageCtx};
use tauri::menu::{ContextMenu, MenuBuilder, MenuItemBuilder};
use tauri::{AppHandle, Emitter, Manager};

pub fn show_page_menu(app: &AppHandle) {
    let Some(window) = app.get_window("main") else {
        return;
    };
    let ctx = {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        core.pending_ctx.clone()
    };
    let Some(ctx) = ctx else {
        return;
    };
    #[cfg(debug_assertions)]
    if std::env::var("PINEA_E2E_NO_MENU").is_ok() {
        return;
    }
    let (can_back, can_forward) = {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        core.tabs
            .get(&ctx.tab_id)
            .map(|rt| (rt.url_idx > 0, rt.url_idx + 1 < rt.url_seq.len()))
            .unwrap_or((false, false))
    };

    let mut b = MenuBuilder::new(app);
    let make = |id: &str, text: &str, enabled: bool, accel: Option<&str>| {
        let mut it = MenuItemBuilder::with_id(id.to_string(), text).enabled(enabled);
        if let Some(a) = accel {
            it = it.accelerator(a);
        }
        it.build(app)
    };

    match make("pctx:back", "后退", can_back, Some("CmdOrCtrl+[")) {
        Ok(it) => b = b.item(&it),
        Err(_) => return,
    }
    match make("pctx:forward", "前进", can_forward, Some("CmdOrCtrl+]")) {
        Ok(it) => b = b.item(&it),
        Err(_) => return,
    }
    match make("pctx:reload", "重新加载", true, Some("CmdOrCtrl+R")) {
        Ok(it) => b = b.item(&it),
        Err(_) => return,
    }
    if let Ok(it) = make("pctx:hard_reload", "强制重新加载", true, Some("CmdOrCtrl+Shift+R")) {
        b = b.item(&it);
    }

    let tab_incognito = {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        core.is_incognito_tab(&ctx.tab_id)
    };
    let is_web = |u: &str| u.starts_with("http://") || u.starts_with("https://");
    if !ctx.link.is_empty() {
        b = b.separator();
        if is_web(&ctx.link) {
            if let Ok(it) = make("pctx:openlink", "在新标签页中打开链接", true, None) {
                b = b.item(&it);
            }
            if tab_incognito {
                if let Ok(it) = make("pctx:openlink_normal", "在普通工作区打开链接", true, None) {
                    b = b.item(&it);
                }
            } else if let Ok(it) = make("pctx:openlink_incognito", "在无痕工作区打开链接", true, None) {
                b = b.item(&it);
            }
        }
        if let Ok(it) = make("pctx:copylink", "复制链接地址", true, None) {
            b = b.item(&it);
        }
    }
    if !ctx.img.is_empty() {
        b = b.separator();
        if is_web(&ctx.img) {
            if let Ok(it) = make("pctx:openimg", "在新标签页中打开图片", true, None) {
                b = b.item(&it);
            }
        }
        if let Ok(it) = make("pctx:copyimg", "复制图片地址", true, None) {
            b = b.item(&it);
        }
    }
    if ctx.has_sel {
        b = b.separator();
        if let Ok(it) = make("pctx:copy", "复制", true, Some("CmdOrCtrl+C")) {
            b = b.item(&it);
        }
    }
    b = b.separator();
    if let Ok(it) = make("pctx:selectall", "全选", true, Some("CmdOrCtrl+A")) {
        b = b.item(&it);
    }
    b = b.separator();
    if let Ok(it) = make("pctx:find", "页内查找…", true, Some("CmdOrCtrl+F")) {
        b = b.item(&it);
    }
    if let Ok(it) = make("pctx:print", "打印…", true, Some("CmdOrCtrl+P")) {
        b = b.item(&it);
    }
    b = b.separator();
    if let Ok(it) = make("pctx:inspect", "检查元素", true, Some("CmdOrCtrl+Alt+I")) {
        b = b.item(&it);
    }

    if let Ok(menu) = b.build() {
        let _ = menu.popup(window);
    }
}

fn copy_text(app: &AppHandle, text: &str, label: &str) {
    if text.is_empty() {
        return;
    }
    clipboard_write(text);
    browser::emit_toast(app, "success", "已复制", label);
}

#[cfg(target_os = "macos")]
fn clipboard_write(text: &str) {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::NSString;
    unsafe {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        let s = NSString::from_str(text);
        pb.setString_forType(&s, NSPasteboardTypeString);
    }
}

#[cfg(not(target_os = "macos"))]
fn clipboard_write(_text: &str) {}

pub fn handle_action(app: &AppHandle, action: &str, ctx: PageCtx) {
    match action {
        "back" => {
            let _ = browser::go_back_internal(app, &ctx.tab_id);
        }
        "forward" => {
            let _ = browser::go_forward_internal(app, &ctx.tab_id);
        }
        "reload" => {
            let _ = browser::reload_internal(app, &ctx.tab_id);
        }
        "hard_reload" => {
            let _ = browser::reload_hard_internal(app, &ctx.tab_id);
        }
        "openlink" => {
            let _ = browser::open_url_internal(
                app,
                &ctx.link,
                browser::OpenOpts {
                    parent_id: Some(ctx.tab_id.clone()),
                    force_new: true,
                    group_id: None,
                    workspace_id: None,
                    incognito: false,
                    force_normal: false,
                },
            );
        }
        "openlink_incognito" => {
            let _ = browser::open_url_internal(
                app,
                &ctx.link,
                browser::OpenOpts {
                    parent_id: None,
                    force_new: true,
                    group_id: None,
                    workspace_id: None,
                    incognito: true,
                    force_normal: false,
                },
            );
        }
        "openlink_normal" => {
            let _ = browser::open_url_internal(
                app,
                &ctx.link,
                browser::OpenOpts {
                    parent_id: None,
                    force_new: true,
                    group_id: None,
                    workspace_id: None,
                    incognito: false,
                    force_normal: true,
                },
            );
            browser::emit_toast(
                app,
                "info",
                "已在普通工作区打开",
                "此后该标签会正常记录历史。",
            );
        }
        "copylink" => copy_text(app, &ctx.link, &ctx.link),
        "openimg" => {
            let _ = browser::open_url_internal(
                app,
                &ctx.img,
                browser::OpenOpts {
                    parent_id: Some(ctx.tab_id.clone()),
                    force_new: true,
                    group_id: None,
                    workspace_id: None,
                    incognito: false,
                    force_normal: false,
                },
            );
        }
        "copyimg" => copy_text(app, &ctx.img, &ctx.img),
        "copy" => {
            browser::eval_in_tab(app, &ctx.tab_id, "document.execCommand('copy')");
            browser::emit_toast(app, "success", "已复制", "已复制所选内容");
        }
        "selectall" => {
            browser::eval_in_tab(
                app,
                &ctx.tab_id,
                "(()=>{try{const r=document.createRange();r.selectNodeContents(document.body);const s=getSelection();s.removeAllRanges();s.addRange(r);}catch(e){}})()",
            );
        }
        "find" => {
            let _ = app.emit("ui-command", "find");
        }
        "print" => {
            browser::print_tab(app, &ctx.tab_id);
        }
        "inspect" => {
            crate::open_devtools(app, Some(&ctx.tab_id));
        }
        _ => {}
    }
}

