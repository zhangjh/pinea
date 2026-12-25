//! 本机系统 WebView 引擎版本，仅用于关于页展示。
//!
//! 松针不内置浏览器内核，这里报告的是系统实际提供的 WebView 运行时：
//! Windows 是 Evergreen WebView2 Runtime（Chromium 版本随运行时自动更新），
//! macOS 是系统 WebKit（随 macOS / Safari 更新一起升级）。读到的值只做展示，
//! 不参与任何行为判断或兼容分支。

use std::sync::OnceLock;

static INFO: OnceLock<String> = OnceLock::new();

/// 引擎描述文本，如 `WebView2 · Chromium 131.0.2903.112`。
pub fn info() -> &'static str {
    INFO.get_or_init(detect).as_str()
}

#[cfg(target_os = "windows")]
fn detect() -> String {
    use webview2_com_sys::Microsoft::Web::WebView2::Win32::
        GetAvailableCoreWebView2BrowserVersionString;
    use windows_core::{PCWSTR, PWSTR};

    // Loader API：只解析已安装的 Evergreen 运行时，不创建环境、不碰 webview，
    // 因此可以在任意线程（包括构造 snapshot 的 worker）调用。
    let mut raw = PWSTR::null();
    if unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut raw) }.is_err() {
        return "WebView2".to_string();
    }
    let version = unsafe { raw.to_string() }.unwrap_or_default();
    unsafe { windows_sys::Win32::System::Com::CoTaskMemFree(raw.as_ptr() as *const _) };
    if version.is_empty() {
        "WebView2".to_string()
    } else {
        format!("WebView2 · Chromium {version}")
    }
}

#[cfg(target_os = "macos")]
fn detect() -> String {
    match safari_version() {
        Some(v) => format!("系统 WebKit · Safari {v}"),
        None => "系统 WebKit".to_string(),
    }
}

/// 系统 WebKit 没有公开的版本 API，它随 Safari 更新发布，因此用 Safari 的
/// 版本号标识（用户可在系统设置里核对）。Safari 在 macOS 11+ 的路径不唯一，
/// 两个常见位置都试一次。
#[cfg(target_os = "macos")]
fn safari_version() -> Option<String> {
    use objc2_foundation::{NSBundle, NSString};

    for path in ["/Applications/Safari.app", "/System/Applications/Safari.app"] {
        let path = NSString::from_str(path);
        let Some(bundle) = NSBundle::bundleWithPath(&path) else {
            continue;
        };
        let key = NSString::from_str("CFBundleShortVersionString");
        let Some(value) = bundle.objectForInfoDictionaryKey(&key) else {
            continue;
        };
        let Ok(text) = value.downcast::<NSString>() else {
            continue;
        };
        let version = text.to_string();
        if !version.is_empty() {
            return Some(version);
        }
    }
    None
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn detect() -> String {
    "WebKitGTK".to_string()
}
