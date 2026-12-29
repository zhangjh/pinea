//! App-wide browser keyboard shortcuts.
//!
//! A local NSEvent monitor sees keys before they reach either the shell page or
//! a page webview (and before native menu key equivalents), so shortcuts such as
//! zoom and fullscreen work wherever focus is.

#[cfg(target_os = "macos")]
pub fn install(shell: &crate::shell::Shell) {
    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask};
    use std::ptr::NonNull;

    let handle = shell.clone();
    let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        let ev = unsafe { event.as_ref() };
        if handle_key(&handle, ev) {
            std::ptr::null_mut()
        } else {
            event.as_ptr()
        }
    });
    unsafe {
        if let Some(monitor) =
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
        {
            // Keep both alive for the app lifetime.
            std::mem::forget(monitor);
        }
    }
    std::mem::forget(block);
}

#[cfg(not(target_os = "macos"))]
pub fn install(_shell: &crate::shell::Shell) {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
enum Shortcut {
    Menu(&'static str),
    CycleTab(i32),
    TabIndex(usize),
    Fullscreen,
    CloseTab,
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn map_key(code: u16, cmd: bool, ctrl: bool, alt: bool, shift: bool, key: &str) -> Option<Shortcut> {
    use Shortcut::*;

    // F11 / F12 (macOS virtual key codes 103 / 111).
    if !cmd && !ctrl && !alt && !shift && code == 103 {
        return Some(Fullscreen);
    }
    if !cmd && !ctrl && !alt && !shift && code == 111 {
        return Some(Menu("devtools_separate"));
    }
    // Control + Tab / Control + Shift + Tab
    if ctrl && !cmd && !alt && code == 48 {
        return Some(CycleTab(if shift { -1 } else { 1 }));
    }

    if cmd && !ctrl && !alt {
        // Zoom works with =/+ and -/0 regardless of shift.
        if matches!(code, 24 | 69) || key == "=" || key == "+" {
            return Some(Menu("zoom_in"));
        }
        if matches!(code, 27 | 78) || key == "-" {
            return Some(Menu("zoom_out"));
        }
        if matches!(code, 29 | 82) || key == "0" {
            return Some(Menu("zoom_reset"));
        }

        if shift {
            return match code {
                3 => Some(Fullscreen),
                0 => Some(Menu("ai_panel")),
                17 => Some(Menu("reopen_closed")),
                45 => Some(Menu("new_incognito")),
                15 => Some(Menu("hard_reload")),
                46 => Some(Menu("budget")),
                30 => Some(CycleTab(1)),
                33 => Some(CycleTab(-1)),
                _ => None,
            };
        }

        return match code {
            17 => Some(Menu("new_tab")),
            13 => Some(CloseTab),
            2 => Some(Menu("bookmark")),
            15 => Some(Menu("reload")),
            37 => Some(Menu("focus_address")),
            3 => Some(Menu("find")),
            11 => Some(Menu("toggle_sidebar")),
            38 => Some(Menu("downloads")),
            40 => Some(Menu("quick_find")),
            35 => Some(Menu("print")),
            33 => Some(Menu("back")),
            30 => Some(Menu("forward")),
            16 => Some(Menu("history")),
            18 => Some(TabIndex(0)),
            19 => Some(TabIndex(1)),
            20 => Some(TabIndex(2)),
            21 => Some(TabIndex(3)),
            23 => Some(TabIndex(4)),
            22 => Some(TabIndex(5)),
            26 => Some(TabIndex(6)),
            28 => Some(TabIndex(7)),
            25 => Some(TabIndex(8)),
            _ => None,
        };
    }

    if cmd && alt && !ctrl {
        return match code {
            34 => Some(Menu("toggle_devtools")),
            38 => Some(Menu("show_console")),
            123 => Some(Menu("back")),
            124 => Some(Menu("forward")),
            _ => None,
        };
    }

    None
}

#[cfg(target_os = "macos")]
fn handle_key(shell: &crate::shell::Shell, ev: &objc2_app_kit::NSEvent) -> bool {
    use objc2_app_kit::NSEventModifierFlags as MF;

    let flags = ev.modifierFlags();
    let cmd = flags.contains(MF::Command);
    let ctrl = flags.contains(MF::Control);
    let alt = flags.contains(MF::Option);
    let shift = flags.contains(MF::Shift);
    let code = ev.keyCode();
    let key = ev
        .charactersIgnoringModifiers()
        .map(|s| s.to_string().to_lowercase())
        .unwrap_or_default();

    let Some(sc) = map_key(code, cmd, ctrl, alt, shift, &key) else {
        return false;
    };
    // The NSEvent monitor runs on the main thread; menu actions may create or
    // close webviews (which requires run_on_main_sync from a worker), so hand
    // them to the blocking pool instead of running them inline.
    match sc {
        Shortcut::Fullscreen => crate::shell::window::toggle_fullscreen(shell),
        Shortcut::CycleTab(dir) => {
            let s = shell.clone();
            crate::shell::runtime::spawn_blocking(move || crate::cycle_tab(&s, dir));
        }
        Shortcut::TabIndex(idx) => {
            let s = shell.clone();
            crate::shell::runtime::spawn_blocking(move || crate::activate_tab_index(&s, idx));
        }
        Shortcut::CloseTab => {
            if !ev.isARepeat() {
                let s = shell.clone();
                crate::shell::runtime::spawn_blocking(move || crate::handle_menu(&s, "close_tab"));
            }
        }
        Shortcut::Menu(id) => {
            let s = shell.clone();
            crate::shell::runtime::spawn_blocking(move || crate::handle_menu(&s, id));
        }
    }
    true
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f12_pops_devtools_out() {
        assert_eq!(map_key(111, false, false, false, false, ""), Some(Shortcut::Menu("devtools_separate")));
        assert_eq!(map_key(103, false, false, false, false, ""), Some(Shortcut::Fullscreen));
    }

    #[test]
    fn zoom_family() {
        assert_eq!(map_key(24, true, false, false, false, "="), Some(Shortcut::Menu("zoom_in")));
        assert_eq!(map_key(24, true, false, false, true, "+"), Some(Shortcut::Menu("zoom_in")));
        assert_eq!(map_key(27, true, false, false, false, "-"), Some(Shortcut::Menu("zoom_out")));
        assert_eq!(map_key(29, true, false, false, false, "0"), Some(Shortcut::Menu("zoom_reset")));
    }

    #[test]
    fn tabs_and_navigation() {
        assert_eq!(map_key(17, true, false, false, false, "t"), Some(Shortcut::Menu("new_tab")));
        assert_eq!(map_key(17, true, false, false, true, "t"), Some(Shortcut::Menu("reopen_closed")));
        assert_eq!(map_key(45, true, false, false, true, "n"), Some(Shortcut::Menu("new_incognito")));
        assert_eq!(map_key(13, true, false, false, false, "w"), Some(Shortcut::CloseTab));
        assert_eq!(map_key(48, false, true, false, false, "\t"), Some(Shortcut::CycleTab(1)));
        assert_eq!(map_key(48, false, true, false, true, "\t"), Some(Shortcut::CycleTab(-1)));
        assert_eq!(map_key(30, true, false, false, true, "}"), Some(Shortcut::CycleTab(1)));
        assert_eq!(map_key(33, true, false, false, false, "["), Some(Shortcut::Menu("back")));
        assert_eq!(map_key(30, true, false, false, false, "]"), Some(Shortcut::Menu("forward")));
        assert_eq!(map_key(123, true, false, true, false, ""), Some(Shortcut::Menu("back")));
        assert_eq!(map_key(18, true, false, false, false, "1"), Some(Shortcut::TabIndex(0)));
        assert_eq!(map_key(25, true, false, false, false, "9"), Some(Shortcut::TabIndex(8)));
        assert_eq!(map_key(37, true, false, false, false, "l"), Some(Shortcut::Menu("focus_address")));
        assert_eq!(map_key(40, true, false, false, false, "k"), Some(Shortcut::Menu("quick_find")));
        assert_eq!(map_key(3, true, false, false, false, "f"), Some(Shortcut::Menu("find")));
        assert_eq!(map_key(46, true, false, false, true, "m"), Some(Shortcut::Menu("budget")));
        assert_eq!(map_key(0, true, false, false, true, "a"), Some(Shortcut::Menu("ai_panel")));
        // Cmd+A 仍是全选（编辑快捷键不拦截）。
        assert_eq!(map_key(0, true, false, false, false, "a"), None);
        assert_eq!(map_key(11, true, false, false, false, "b"), Some(Shortcut::Menu("toggle_sidebar")));
        assert_eq!(map_key(38, true, false, false, false, "j"), Some(Shortcut::Menu("downloads")));
        assert_eq!(map_key(16, true, false, false, false, "y"), Some(Shortcut::Menu("history")));
        assert_eq!(map_key(15, true, false, false, false, "r"), Some(Shortcut::Menu("reload")));
        assert_eq!(map_key(15, true, false, false, true, "r"), Some(Shortcut::Menu("hard_reload")));
        assert_eq!(map_key(35, true, false, false, false, "p"), Some(Shortcut::Menu("print")));
        assert_eq!(map_key(34, true, false, true, false, "i"), Some(Shortcut::Menu("toggle_devtools")));
        assert_eq!(map_key(38, true, false, true, false, "j"), Some(Shortcut::Menu("show_console")));
    }

    #[test]
    fn fullscreen_and_editing_untouched() {
        assert_eq!(map_key(3, true, true, false, false, "f"), None);
        assert_eq!(map_key(3, true, false, false, true, "f"), Some(Shortcut::Fullscreen));
        assert_eq!(map_key(103, false, false, false, false, ""), Some(Shortcut::Fullscreen));
        assert_eq!(map_key(2, true, false, false, false, "d"), Some(Shortcut::Menu("bookmark")));
        assert_eq!(map_key(2, true, false, false, true, "d"), None);
        // Editing shortcuts are left to the system.
        assert_eq!(map_key(8, true, false, false, false, "c"), None);
        assert_eq!(map_key(9, true, false, false, false, "v"), None);
        assert_eq!(map_key(0, true, false, false, false, "a"), None);
        assert_eq!(map_key(6, true, false, false, false, "z"), None);
        assert_eq!(map_key(12, true, false, false, false, "q"), None);
    }
}
