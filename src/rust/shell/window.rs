//! Main tao window: creation, chrome actions (drag/minimize/maximize/close/
//! fullscreen) and minimum-size updates driven by the shell zoom.

use super::{Shell, UserEvent};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Fullscreen, Window, WindowBuilder};
#[cfg(not(target_os = "macos"))]
use tao::window::Icon;

pub const TITLE: &str = "松针 Pinea";

/// 256px asset (128x128@2x.png): Windows ICON_BIG (taskbar button), Linux
/// single window icon, macOS Dock icon.
const ICON_PNG_LARGE: &[u8] = include_bytes!("../../../resources/icons/128x128@2x.png");
/// 32px asset: Windows ICON_SMALL (title bar / Alt-Tab entry).
#[cfg(target_os = "windows")]
const ICON_PNG_SMALL: &[u8] = include_bytes!("../../../resources/icons/32x32.png");

/// tao takes icons as raw RGBA; the repo's PNGs are 16-bit RGBA, so decode
/// and normalise them to 8-bit RGBA first.
#[cfg(not(target_os = "macos"))]
fn decode_png_icon(png_bytes: &[u8]) -> Option<Icon> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    Icon::from_rgba(buf, info.width, info.height).ok()
}

/// Apply the embedded Pinea icon to a built window (main window and popups).
///
/// - Windows: `set_window_icon` only sets ICON_SMALL; the taskbar button and
///   Alt-Tab use ICON_BIG, which needs `WindowExtWindows::set_taskbar_icon`.
///   Without both, the taskbar button shows the generic blank executable icon.
/// - Linux (GTK): single window icon from the 256px asset.
/// - macOS: tao ignores window icons; the Dock icon is set via
///   `set_dock_icon` (NSApplication) instead.
pub fn apply_app_icon(window: &Window) {
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        if let Some(icon) = decode_png_icon(ICON_PNG_SMALL) {
            window.set_window_icon(Some(icon));
        }
        if let Some(icon) = decode_png_icon(ICON_PNG_LARGE) {
            window.set_taskbar_icon(Some(icon));
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(icon) = decode_png_icon(ICON_PNG_LARGE) {
            window.set_window_icon(Some(icon));
        }
    }
    #[cfg(target_os = "macos")]
    let _ = window;
}

/// Set the macOS Dock / Cmd-Tab icon from the embedded PNG. Must run on the
/// main thread (call from inside the event loop). Only needed when the
/// executable runs outside a .app bundle (cargo run, bare binary); harmless
/// inside a bundle as well.
#[cfg(target_os = "macos")]
pub fn set_dock_icon() {
    use objc2::AllocAnyThread;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(ICON_PNG_LARGE);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setApplicationIconImage(Some(&image)) };
}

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
    // Windows Hello 的系统验证对话框需要挂靠在主窗口上（保险库系统解锁用）。
    #[cfg(target_os = "windows")]
    crate::vault::platform::set_main_hwnd(tao_hwnd(&window));
    apply_app_icon(&window);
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


#[cfg(test)]
mod tests {
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn embedded_app_icon_decodes() {
        assert!(super::decode_png_icon(super::ICON_PNG_LARGE).is_some());
        #[cfg(target_os = "windows")]
        assert!(super::decode_png_icon(super::ICON_PNG_SMALL).is_some());
    }
}
