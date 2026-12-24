//! 默认浏览器身份（系统集成）。
//!
//! 浏览器必须让系统知道"我也能打开 http/https"，否则设置页里不会出现松针
//! 这一项。三个平台的形态不同：
//!
//! - Windows：默认浏览器由用户在内置的"默认应用"页确认，任何应用都无法
//!   静默接管。所以只做两件事：把松针登记成候选浏览器（HKCU，无需管理员
//!   权限），再把系统设置页定位到松针条目；用户点"设为默认"完成最后一步。
//! - macOS：身份来自 `.app` bundle 的 `Info.plist`（`CFBundleURLTypes` 声明
//!   http/https），默认项由 LaunchServices 记录。启动时用
//!   `LSSetDefaultHandlerForURLScheme` 直接设置；系统要求确认时退回打开
//!   「桌面与程序坞」设置页。裸二进制（`cargo run`）没有 bundle 身份，
//!   返回 `supported=false`。
//! - Linux：身份来自 `~/.local/share/applications/pinea.desktop`（声明
//!   `x-scheme-handler/http(s)`），默认项由 `xdg-settings` / `mimeapps.list`
//!   记录，全部是用户级文件，无需 root。

use serde::Serialize;

use super::Shell;
use crate::db::{get_setting, set_setting};

/// 用户点了"不再提醒"后写入的设置键。
const DISMISS_KEY: &str = "default_browser_prompt_dismissed";

/// 设置页"默认浏览器"卡片的状态。
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct DefaultBrowserStatus {
    /// 当前运行形态能否注册成系统浏览器（macOS 裸二进制为 false）。
    pub supported: bool,
    /// 系统已把 http/https 链接交给松针。
    pub is_default: bool,
    /// 松针已出现在系统的浏览器候选列表里。
    pub registered: bool,
}

/// 启动时是否提醒把松针设为默认浏览器：能设置、当前不是默认、且用户没选过
/// "不再提醒"。
pub fn nag_pending(shell: &Shell) -> bool {
    let dismissed = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        get_setting(&core.db, DISMISS_KEY).as_deref() == Some("1")
    };
    if dismissed {
        return false;
    }
    let st = status();
    st.supported && !st.is_default
}

/// 记住"不再提醒"，之后启动不再弹。
pub fn dismiss_nag(shell: &Shell) {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let _ = set_setting(&core.db, DISMISS_KEY, "1");
}

/// 读取当前状态；纯查询，不会修改系统。
pub fn status() -> DefaultBrowserStatus {
    #[cfg(target_os = "windows")]
    {
        win::status()
    }
    #[cfg(target_os = "macos")]
    {
        mac::status()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        linux::status()
    }
}

/// 设为默认浏览器。
pub fn set_default() -> Result<DefaultBrowserStatus, String> {
    #[cfg(target_os = "windows")]
    {
        win::register()?;
        win::open_default_apps()?;
        Ok(win::status())
    }
    #[cfg(target_os = "macos")]
    {
        mac::set_default()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        linux::set_default()
    }
}

// ---------------------------------------------------------------------------
// Linux: 用户级 .desktop 入口
// ---------------------------------------------------------------------------

/// `.desktop` 文件名（也是 `xdg-settings` / `xdg-mime` 里引用的 desktop id）。
/// 只在 Linux 与单测里使用。
#[allow(dead_code)]
pub const DESKTOP_ID: &str = "pinea.desktop";

/// 生成浏览器入口。纯函数，便于在任意平台上验证内容。
///
/// `%u` 让桌面环境把链接作为唯一 URL 参数传入；`MimeType` 里的
/// `x-scheme-handler/*` 是能被列为默认浏览器的关键。
#[allow(dead_code)]
pub fn desktop_entry(exec: &str, icon: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.5\n\
         Name=松针 Pinea\n\
         GenericName=Web Browser\n\
         Comment=轻量、AI 原生的桌面浏览器\n\
         Exec=\"{exec}\" %u\n\
         Icon={icon}\n\
         Terminal=false\n\
         StartupNotify=true\n\
         StartupWMClass=pinea\n\
         Categories=Network;WebBrowser;\n\
         MimeType=text/html;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;\n"
    )
}

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use super::{desktop_entry, DefaultBrowserStatus, DESKTOP_ID};
    use std::path::PathBuf;
    use std::process::Command;

    /// 128x128@2x（256px）图标，直接写进用户图标目录，不依赖系统图标主题。
    const ICON_PNG: &[u8] = include_bytes!("../../../resources/icons/128x128@2x.png");

    fn data_home() -> PathBuf {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .unwrap_or_else(|| PathBuf::from(".local/share"))
    }

    fn desktop_path() -> PathBuf {
        data_home().join("applications").join(DESKTOP_ID)
    }

    fn icon_path() -> PathBuf {
        data_home()
            .join("icons/hicolor/256x256/apps")
            .join("pinea.png")
    }

    fn query_default(scheme: &str) -> Option<String> {
        let out = Command::new("xdg-mime")
            .args(["query", "default", scheme])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub fn status() -> DefaultBrowserStatus {
        let desktop = desktop_path().exists();
        let default_of = |scheme: &str| query_default(scheme).as_deref() == Some(DESKTOP_ID);
        DefaultBrowserStatus {
            supported: true,
            is_default: default_of("x-scheme-handler/http") && default_of("x-scheme-handler/https"),
            registered: desktop,
        }
    }

    pub fn set_default() -> Result<DefaultBrowserStatus, String> {
        let exe = std::env::current_exe()
            .map_err(|e| format!("无法获取程序路径：{e}"))?
            .to_string_lossy()
            .to_string();

        let icon = icon_path();
        if let Some(dir) = icon.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("无法创建图标目录：{e}"))?;
        }
        std::fs::write(&icon, ICON_PNG).map_err(|e| format!("无法写入图标：{e}"))?;

        let desktop = desktop_path();
        if let Some(dir) = desktop.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("无法创建 applications 目录：{e}"))?;
        }
        std::fs::write(&desktop, desktop_entry(&exe, "pinea"))
            .map_err(|e| format!("无法写入 .desktop 入口：{e}"))?;

        // 刷新桌面数据库（缺少 update-desktop-database 时忽略）。
        let _ = Command::new("update-desktop-database")
            .arg(desktop.parent().unwrap_or(&data_home().join("applications")))
            .status();

        let set = Command::new("xdg-settings")
            .args(["set", "default-web-browser", DESKTOP_ID])
            .status();
        if !matches!(set, Ok(s) if s.success()) {
            // 没有 xdg-settings 的桌面环境直接改 MIME 关联。
            let mime = Command::new("xdg-mime")
                .args([
                    "default",
                    DESKTOP_ID,
                    "x-scheme-handler/http",
                    "x-scheme-handler/https",
                ])
                .status();
            if !matches!(mime, Ok(s) if s.success()) {
                return Err("无法调用 xdg-settings / xdg-mime 设置默认浏览器".into());
            }
        }
        Ok(status())
    }
}

// ---------------------------------------------------------------------------
// macOS: LaunchServices
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod mac {
    use super::DefaultBrowserStatus;
    use std::ffi::c_void;

    /// `kCFStringEncodingUTF8`
    const UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithBytes(
            alloc: *const c_void,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external: u8,
        ) -> *mut c_void;
        fn CFStringGetCString(
            s: *const c_void,
            buffer: *mut u8,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn LSCopyDefaultHandlerForURLScheme(scheme: *const c_void) -> *mut c_void;
        fn LSSetDefaultHandlerForURLScheme(scheme: *const c_void, handler: *const c_void) -> i32;
    }

    fn cfstring(s: &str) -> Option<*mut c_void> {
        let bytes = s.as_bytes();
        let r = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                UTF8,
                0,
            )
        };
        if r.is_null() {
            None
        } else {
            Some(r)
        }
    }

    /// CFString -> Rust String（调用方负责释放）。
    fn cf_to_string(cf: *mut c_void) -> Option<String> {
        if cf.is_null() {
            return None;
        }
        let mut buf = [0u8; 1024];
        let ok = unsafe { CFStringGetCString(cf, buf.as_mut_ptr(), buf.len() as isize, UTF8) };
        if ok == 0 {
            return None;
        }
        let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        Some(String::from_utf8_lossy(&buf[..end]).to_string())
    }

    /// 当前处理该协议的 bundle id。
    fn handler_of(scheme: &str) -> Option<String> {
        let s = cfstring(scheme)?;
        let h = unsafe { LSCopyDefaultHandlerForURLScheme(s) };
        unsafe { CFRelease(s) };
        let out = cf_to_string(h);
        if !h.is_null() {
            unsafe { CFRelease(h) };
        }
        out
    }

    /// 是否运行在 `.app` bundle 里（`cargo run` 的裸二进制没有系统身份）。
    fn in_bundle() -> bool {
        std::env::current_exe()
            .map(|p| {
                let p = p.to_string_lossy();
                p.contains(".app/Contents/MacOS/")
            })
            .unwrap_or(false)
    }

    pub fn status() -> DefaultBrowserStatus {
        let bundle = in_bundle();
        let default_of = |scheme: &str| handler_of(scheme).as_deref() == Some(super::APP_BUNDLE_ID);
        DefaultBrowserStatus {
            supported: bundle,
            is_default: bundle && default_of("http") && default_of("https"),
            registered: bundle,
        }
    }

    /// 打开「系统设置 → 桌面与程序坞」（macOS 13+ 的默认浏览器入口）。
    fn open_settings() {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.Desktop-Settings.extension")
            .spawn();
    }

    pub fn set_default() -> Result<DefaultBrowserStatus, String> {
        if !in_bundle() {
            return Err("需要 .app 安装包才能注册为系统浏览器".into());
        }
        let handler = cfstring(super::APP_BUNDLE_ID)
            .ok_or_else(|| "无法构造 bundle id".to_string())?;
        for scheme in ["http", "https"] {
            if let Some(s) = cfstring(scheme) {
                unsafe {
                    LSSetDefaultHandlerForURLScheme(s, handler);
                }
                unsafe { CFRelease(s) };
            }
        }
        unsafe { CFRelease(handler) };

        let st = status();
        if !st.is_default {
            // 新版 macOS 可能要求用户在系统设置里确认。
            open_settings();
        }
        Ok(st)
    }
}

/// Bundle identifier；同时是 macOS LaunchServices 里比对默认处理程序的值，
/// 必须与打包出的 `Info.plist` 中 `CFBundleIdentifier` 一致（只在 macOS 使用）。
#[allow(dead_code)]
pub const APP_BUNDLE_ID: &str = "cn.zhangjh.pinea";

// ---------------------------------------------------------------------------
// Windows: HKCU 能力项
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod win {
    use super::DefaultBrowserStatus;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    /// `Software\RegisteredApplications` 里的名称，也是系统设置深链的参数。
    const APP_KEY: &str = "Pinea";
    /// 文件关联（.htm/.html）与 URL 关联各用一个 ProgID，和 Firefox 的做法一致。
    const HTML_PROGID: &str = "PineaHTML";
    const URL_PROGID: &str = "PineaURL";
    const CAPABILITIES: &str = "Software\\Pinea\\Capabilities";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn create_key(path: &str) -> Result<HKEY, String> {
        let p = wide(path);
        let mut key: HKEY = std::ptr::null_mut();
        let mut disposition = 0u32;
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                p.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut key,
                &mut disposition,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(format!("无法写入注册表项 {path}（错误码 {rc}）"));
        }
        Ok(key)
    }

    fn close(key: HKEY) {
        unsafe {
            RegCloseKey(key);
        }
    }

    /// 写字符串值；`name` 为空串表示默认值。
    fn set_value(key: HKEY, name: &str, value: &str) -> Result<(), String> {
        let n = wide(name);
        // REG_SZ 的长度包含结尾的 NUL。
        let v: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * std::mem::size_of::<u16>())
        };
        let rc = unsafe {
            RegSetValueExW(
                key,
                n.as_ptr(),
                0,
                REG_SZ,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(format!("无法写入注册表值 {name}（错误码 {rc}）"));
        }
        Ok(())
    }

    pub(super) fn set_string(path: &str, name: &str, value: &str) -> Result<(), String> {
        let key = create_key(path)?;
        let r = set_value(key, name, value);
        close(key);
        r
    }

    pub(super) fn get_string(path: &str, name: &str) -> Option<String> {
        let p = wide(path);
        let n = wide(name);
        let mut buf = [0u16; 1024];
        let mut size = (buf.len() * std::mem::size_of::<u16>()) as u32;
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                p.as_ptr(),
                n.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut std::ffi::c_void,
                &mut size,
            )
        };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let len = (size as usize / std::mem::size_of::<u16>()).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..len.min(buf.len() - 1)]))
    }

    /// 系统为某个协议选定的 ProgID（用户没设过默认时为空）。
    fn user_choice(scheme: &str) -> Option<String> {
        get_string(
            &format!(
                "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\{scheme}\\UserChoice"
            ),
            "ProgId",
        )
    }

    pub fn status() -> DefaultBrowserStatus {
        let default_of = |scheme: &str| {
            user_choice(scheme)
                .map(|p| p.starts_with(APP_KEY))
                .unwrap_or(false)
        };
        DefaultBrowserStatus {
            supported: true,
            is_default: default_of("http") && default_of("https"),
            registered: get_string("Software\\RegisteredApplications", APP_KEY).is_some(),
        }
    }

    /// 把当前可执行文件登记成系统浏览器候选（HKCU，随用户态生效，无需提权）。
    pub fn register() -> Result<(), String> {
        let exe = std::env::current_exe()
            .map_err(|e| format!("无法获取程序路径：{e}"))?
            .to_string_lossy()
            .to_string();
        let icon = format!("{exe},0");
        let command = format!("\"{exe}\" \"%1\"");

        set_string(CAPABILITIES, "ApplicationName", "松针 Pinea")?;
        set_string(
            CAPABILITIES,
            "ApplicationDescription",
            "轻量、AI 原生的桌面浏览器",
        )?;
        set_string(CAPABILITIES, "ApplicationIcon", &icon)?;
        let files = format!("{CAPABILITIES}\\FileAssociations");
        set_string(&files, ".html", HTML_PROGID)?;
        set_string(&files, ".htm", HTML_PROGID)?;
        let urls = format!("{CAPABILITIES}\\URLAssociations");
        set_string(&urls, "http", URL_PROGID)?;
        set_string(&urls, "https", URL_PROGID)?;

        // 出现在"默认应用"的浏览器候选列表里靠这一项。
        set_string("Software\\RegisteredApplications", APP_KEY, CAPABILITIES)?;

        let html = format!("Software\\Classes\\{HTML_PROGID}");
        set_string(&html, "", "松针 HTML 文档")?;
        set_string(&html, "FriendlyTypeName", "松针 HTML 文档")?;
        set_string(&html, "DefaultIcon", &icon)?;
        set_string(&format!("{html}\\shell\\open\\command"), "", &command)?;

        let url = format!("Software\\Classes\\{URL_PROGID}");
        set_string(&url, "", "松针 URL")?;
        // 空值即为"这是一个 URL 协议"的标记。
        set_string(&url, "URL Protocol", "")?;
        set_string(&url, "DefaultIcon", &icon)?;
        set_string(&format!("{url}\\shell\\open\\command"), "", &command)?;
        Ok(())
    }

    /// 打开系统"默认应用"页并定位到松针条目（Win11 支持 registeredAppUser
    /// 参数；旧版本忽略参数时退回普通页面）。
    pub fn open_default_apps() -> Result<(), String> {
        if shell_open("ms-settings:defaultapps?registeredAppUser=Pinea") {
            return Ok(());
        }
        if shell_open("ms-settings:defaultapps") {
            return Ok(());
        }
        Err("无法打开系统默认应用设置".into())
    }

    fn shell_open(target: &str) -> bool {
        let op = wide("open");
        let t = wide(target);
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                t.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        // 成功时返回大于 32 的 HINSTANCE 值。
        rc as isize > 32
    }
}

#[cfg(test)]
mod tests {
    use super::desktop_entry;

    #[test]
    fn desktop_entry_declares_http_handlers() {
        let d = desktop_entry("/opt/pinea/pinea", "pinea");
        assert!(d.starts_with("[Desktop Entry]\n"));
        assert!(d.contains("Exec=\"/opt/pinea/pinea\" %u\n"));
        assert!(d.contains("Icon=pinea\n"));
        assert!(d.contains("x-scheme-handler/http;"));
        assert!(d.contains("x-scheme-handler/https;"));
        assert!(d.contains("MimeType=text/html;application/xhtml+xml;"));
        assert!(d.contains("Type=Application"));
        // 每个键一行，避免桌面环境解析出错。
        for line in d.lines().skip(1) {
            assert!(line.contains('='), "bad line: {line}");
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod win_tests {
    use super::win::{get_string, set_string};
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};

    /// 写入/读取/删除的往返验证，使用一次性 key，不触碰真实的浏览器注册项。
    #[test]
    fn registry_roundtrip() {
        let path = "Software\\Pinea\\__test_capabilities";
        set_string(path, "ApplicationName", "松针 Pinea").unwrap();
        set_string(path, "", "默认值").unwrap();
        set_string(&format!("{path}\\URLAssociations"), "https", "PineaURL").unwrap();

        assert_eq!(
            get_string(path, "ApplicationName").as_deref(),
            Some("松针 Pinea")
        );
        assert_eq!(get_string(path, "").as_deref(), Some("默认值"));
        assert_eq!(
            get_string(&format!("{path}\\URLAssociations"), "https").as_deref(),
            Some("PineaURL")
        );
        assert_eq!(get_string(path, "missing"), None);

        let p: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, p.as_ptr());
        }
        assert_eq!(get_string(path, "ApplicationName"), None);
    }

    #[test]
    fn windows_status_is_supported() {
        let st = super::status();
        assert!(st.supported);
    }
}
