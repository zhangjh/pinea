use crate::browser::{self, PageCtx};
use crate::shell::Shell;

/// Build and pop up the page context menu with muda.
///
/// The menu is created and shown on the tao main thread (macOS requires it;
/// Windows TrackPopupMenu pumps its own message loop there). Item activations
/// are delivered through the global `muda::MenuEvent` handler installed in
/// `shell::run`, which proxies the id (`pctx:*`) back into `handle_menu`.
pub fn show_page_menu(shell: &Shell) {
    let Some((ctx, can_back, can_forward, tab_incognito, label)) = ({
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.pending_ctx.clone().map(|ctx| {
            let (can_back, can_forward) = core
                .tabs
                .get(&ctx.tab_id)
                .map(|rt| (rt.url_idx > 0, rt.url_idx + 1 < rt.url_seq.len()))
                .unwrap_or((false, false));
            let tab_incognito = core.is_incognito_tab(&ctx.tab_id);
            let label = core
                .tabs
                .get(&ctx.tab_id)
                .and_then(|rt| rt.label.clone())
                .unwrap_or_else(|| "main".to_string());
            (ctx, can_back, can_forward, tab_incognito, label)
        })
    }) else {
        return;
    };
    #[cfg(debug_assertions)]
    if std::env::var("PINEA_E2E_NO_MENU").is_ok() {
        return;
    }

    #[cfg(not(target_os = "macos"))]
    let _ = &label;
    shell.run_on_main(move |ms| {
        let menu = build_page_menu(&ctx, can_back, can_forward, tab_incognito);
        #[cfg(target_os = "windows")]
        {
            use muda::ContextMenu;
            use tao::platform::windows::WindowExtWindows;
            if let Some(w) = ms.window.as_ref() {
                let hwnd = w.hwnd();
                // SAFETY: hwnd is the live main window on the main thread.
                unsafe {
                    let _ = menu.show_context_menu_for_hwnd(hwnd, None);
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            use muda::ContextMenu;
            use wry::WebViewExtMacOS;
            if let Some(wv) = ms.webviews.get(&label) {
                // SAFETY: main thread; WryWebView is a live WKWebView (NSView).
                let view = wv.webview();
                let ptr = &*view as *const _ as *const std::ffi::c_void;
                unsafe {
                    let _ = menu.show_context_menu_for_nsview(ptr, None);
                }
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = (&label, &menu);
        }
    });
}

fn add_item(menu: &muda::Menu, id: &str, text: &str, enabled: bool, accel: Option<&str>) {
    let accel = accel.and_then(|a| a.parse::<muda::accelerator::Accelerator>().ok());
    let it = muda::MenuItem::with_id(id.to_string(), text, enabled, accel);
    let _ = menu.append(&it);
}

fn add_sep(menu: &muda::Menu) {
    let _ = menu.append(&muda::PredefinedMenuItem::separator());
}

fn build_page_menu(
    ctx: &PageCtx,
    can_back: bool,
    can_forward: bool,
    tab_incognito: bool,
) -> muda::Menu {
    let menu = muda::Menu::new();
    let is_web = |u: &str| u.starts_with("http://") || u.starts_with("https://");

    add_item(&menu, "pctx:back", "后退", can_back, Some("CmdOrCtrl+["));
    add_item(&menu, "pctx:forward", "前进", can_forward, Some("CmdOrCtrl+]"));
    add_item(&menu, "pctx:reload", "重新加载", true, Some("CmdOrCtrl+R"));
    add_item(
        &menu,
        "pctx:hard_reload",
        "强制重新加载",
        true,
        Some("CmdOrCtrl+Shift+R"),
    );

    if !ctx.link.is_empty() {
        add_sep(&menu);
        if is_web(&ctx.link) {
            add_item(&menu, "pctx:openlink", "在新标签页中打开链接", true, None);
            if tab_incognito {
                add_item(&menu, "pctx:openlink_normal", "在普通工作区打开链接", true, None);
            } else {
                add_item(&menu, "pctx:openlink_incognito", "在无痕工作区打开链接", true, None);
            }
        }
        add_item(&menu, "pctx:copylink", "复制链接地址", true, None);
    }
    if !ctx.img.is_empty() {
        add_sep(&menu);
        if is_web(&ctx.img) {
            add_item(&menu, "pctx:openimg", "在新标签页中打开图片", true, None);
        }
        add_item(&menu, "pctx:copyimg", "复制图片地址", true, None);
    }
    if ctx.has_sel {
        add_sep(&menu);
        add_item(&menu, "pctx:copy", "复制", true, Some("CmdOrCtrl+C"));
    }
    add_sep(&menu);
    add_item(&menu, "pctx:selectall", "全选", true, Some("CmdOrCtrl+A"));
    add_sep(&menu);
    add_item(&menu, "pctx:find", "页内查找…", true, Some("CmdOrCtrl+F"));
    add_item(&menu, "pctx:print", "打印…", true, Some("CmdOrCtrl+P"));
    add_sep(&menu);
    add_item(&menu, "pctx:inspect", "检查元素", true, Some("CmdOrCtrl+Alt+I"));
    menu
}

fn copy_text(shell: &Shell, text: &str, label: &str) {
    if text.is_empty() {
        return;
    }
    clipboard_write(text);
    browser::emit_toast(shell, "success", "已复制", label);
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

pub fn handle_action(shell: &Shell, action: &str, ctx: PageCtx) {
    match action {
        "back" => {
            let _ = browser::go_back_internal(shell, &ctx.tab_id);
        }
        "forward" => {
            let _ = browser::go_forward_internal(shell, &ctx.tab_id);
        }
        "reload" => {
            let _ = browser::reload_internal(shell, &ctx.tab_id);
        }
        "hard_reload" => {
            let _ = browser::reload_hard_internal(shell, &ctx.tab_id);
        }
        "openlink" => {
            let _ = browser::open_url_internal(
                shell,
                &ctx.link,
                browser::OpenOpts {
                    parent_id: Some(ctx.tab_id.clone()),
                    force_new: true,
                    group_id: None,
                    workspace_id: None,
                    incognito: false,
                    force_normal: false,
                    script_opened: false,
                },
            );
        }
        "openlink_incognito" => {
            let _ = browser::open_url_internal(
                shell,
                &ctx.link,
                browser::OpenOpts {
                    parent_id: None,
                    force_new: true,
                    group_id: None,
                    workspace_id: None,
                    incognito: true,
                    force_normal: false,
                    script_opened: false,
                },
            );
        }
        "openlink_normal" => {
            let _ = browser::open_url_internal(
                shell,
                &ctx.link,
                browser::OpenOpts {
                    parent_id: None,
                    force_new: true,
                    group_id: None,
                    workspace_id: None,
                    incognito: false,
                    force_normal: true,
                    script_opened: false,
                },
            );
            browser::emit_toast(
                shell,
                "info",
                "已在普通工作区打开",
                "此后该标签会正常记录历史。",
            );
        }
        "copylink" => copy_text(shell, &ctx.link, &ctx.link),
        "openimg" => {
            let _ = browser::open_url_internal(
                shell,
                &ctx.img,
                browser::OpenOpts {
                    parent_id: Some(ctx.tab_id.clone()),
                    force_new: true,
                    group_id: None,
                    workspace_id: None,
                    incognito: false,
                    force_normal: false,
                    script_opened: false,
                },
            );
        }
        "copyimg" => copy_text(shell, &ctx.img, &ctx.img),
        "copy" => {
            browser::eval_in_tab(shell, &ctx.tab_id, "document.execCommand('copy')");
            browser::emit_toast(shell, "success", "已复制", "已复制所选内容");
        }
        "selectall" => {
            browser::eval_in_tab(
                shell,
                &ctx.tab_id,
                "(()=>{try{const r=document.createRange();r.selectNodeContents(document.body);const s=getSelection();s.removeAllRanges();s.addRange(r);}catch(e){}})()",
            );
        }
        "find" => {
            shell.emit("ui-command", "find");
        }
        "print" => {
            browser::print_tab(shell, &ctx.tab_id);
        }
        "inspect" => {
            crate::open_devtools(shell, Some(&ctx.tab_id));
        }
        _ => {}
    }
}
