//! Main tao window: creation, chrome actions (drag/minimize/maximize/close/
//! fullscreen) and minimum-size updates driven by the shell zoom.

use super::{Shell, UserEvent};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Fullscreen, Window, WindowBuilder};

pub const TITLE: &str = "松针 Pinea";
/// Default 1440×900 inner size, min 1040×660 (WINDOW_MIN_W/H in browser.rs).
pub const DEFAULT_W: f64 = 1440.0;
pub const DEFAULT_H: f64 = 900.0;
pub const MIN_W: f64 = 1040.0;
pub const MIN_H: f64 = 660.0;

pub fn build_main_window(elwt: &EventLoopWindowTarget<UserEvent>) -> Result<Window, String> {
    let mut builder = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(DEFAULT_W, DEFAULT_H))
        .with_min_inner_size(LogicalSize::new(MIN_W, MIN_H));

    // macOS: titleBarStyle Overlay + hiddenTitle.
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::WindowBuilderExtMacOS;
        builder = builder
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true);
    }
    // Windows: decorations:false + shadow:true.
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder = builder.with_decorations(false).with_undecorated_shadow(true);
    }

    let window = builder.build(elwt).map_err(|e| e.to_string())?;
    center_window(&window);
    // Start maximized; maximizing after centering keeps the restored
    // (non-maximized) position centered.
    window.set_maximized(true);
    Ok(window)
}

fn center_window(window: &Window) {
    let Some(monitor) = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
    else {
        return;
    };
    let screen = monitor.size();
    let origin = monitor.position();
    let outer = window.outer_size();
    let x = origin.x + (screen.width as i32 - outer.width as i32) / 2;
    let y = origin.y + (screen.height as i32 - outer.height as i32) / 2;
    window.set_outer_position(PhysicalPosition::new(x, y));
}

/// Shell chrome actions (`window_ctl` command on all platforms). On Windows
/// the custom title bar replaces the native one, on macOS the content is drawn
/// under the title bar, so dragging and the min/max/close buttons route here.
pub fn window_ctl(shell: &Shell, action: &str) {
    match action {
        "drag" => drag(shell),
        "minimize" => {
            shell.run_on_main(|ms| {
                if let Some(w) = ms.window.as_ref() {
                    w.set_minimized(true);
                }
            });
        }
        "toggle_maximize" => {
            shell.run_on_main(|ms| {
                let Some(w) = ms.window.as_ref() else {
                    return;
                };
                let zoomed = {
                    #[cfg(target_os = "windows")]
                    {
                        is_zoomed(w)
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        w.is_maximized()
                    }
                };
                w.set_maximized(!zoomed);
            });
        }
        "close" => shell.quit(),
        "toggle_fullscreen" => toggle_fullscreen(shell),
        _ => {}
    }
}

fn drag(shell: &Shell) {
    #[cfg(target_os = "windows")]
    {
        // A maximized window has to be restored before the caption drag can
        // start, and that has to wait for real pointer movement, so this runs
        // on its own thread. Only the HWND is handed over; the tao window
        // itself stays on the main thread.
        let Some(hwnd) = shell
            .run_on_main_sync(|ms| ms.window.as_ref().map(tao_hwnd))
            .flatten()
        else {
            return;
        };
        let shell = shell.clone();
        std::thread::spawn(move || {
            if is_zoomed_hwnd(hwnd) && !restore_for_drag(hwnd) {
                return;
            }
            shell.run_on_main(|ms| {
                if let Some(w) = ms.window.as_ref() {
                    let _ = w.drag_window();
                }
            });
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        shell.run_on_main(|ms| {
            if let Some(w) = ms.window.as_ref() {
                let _ = w.drag_window();
            }
        });
    }
}

#[cfg(target_os = "windows")]
fn tao_hwnd(w: &Window) -> isize {
    use tao::platform::windows::WindowExtWindows;
    w.hwnd()
}

/// Read the maximized state from Windows itself: a drag can restore the window
/// behind tao's back, so its cached flag is not trustworthy here.
#[cfg(target_os = "windows")]
fn is_zoomed(window: &Window) -> bool {
    is_zoomed_hwnd(tao_hwnd(window))
}

#[cfg(target_os = "windows")]
fn is_zoomed_hwnd(hwnd: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed;
    unsafe { IsZoomed(hwnd as *mut std::ffi::c_void) != 0 }
}

/// Restore a maximized window under the cursor so a caption drag can start.
///
/// Waits for real pointer movement first: a plain click on the bar must not
/// unmaximize the window. Returns false when the button was released without a
/// drag, true once the window is restored and ready to be dragged.
#[cfg(target_os = "windows")]
fn restore_for_drag(hwnd: isize) -> bool {
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowRect, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOSIZE,
        SWP_NOZORDER, SW_RESTORE,
    };

    let hwnd = hwnd as *mut std::ffi::c_void;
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
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let _ = GetWindowRect(hwnd, &mut r);
        let width = (r.right - r.left).max(1);
        let ratio = ((start.x - r.left) as f64 / width as f64).clamp(0.0, 1.0);
        let offset_y = start.y - r.top;
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let mut nr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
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

    // Restored through Win32: the caller re-checks the maximized state with
    // `IsZoomed` (not tao's cached flag) before deciding what to do, and the
    // drag request is queued on the main thread afterwards.
    true
}

pub fn toggle_fullscreen(shell: &Shell) {
    shell.run_on_main(|ms| {
        let Some(w) = ms.window.as_ref() else {
            return;
        };
        let cur = w.fullscreen().is_some();
        w.set_fullscreen(if cur {
            None
        } else {
            Some(Fullscreen::Borderless(None))
        });
    });
    let s = shell.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(900));
        crate::browser::apply_layout(&s);
    });
}

/// Update the OS minimum inner size, restoring the maximized state that tao's
/// `set_min_inner_size` (SetWindowPos) silently drops on Windows.
pub fn set_min_inner_size(shell: &Shell, width: f64, height: f64) {
    shell.run_on_main(move |ms| {
        let Some(w) = ms.window.as_ref() else {
            return;
        };
        let was_maximized = w.is_maximized();
        w.set_min_inner_size(Some(LogicalSize::new(width, height)));
        if was_maximized {
            w.set_maximized(true);
        }
    });
}
