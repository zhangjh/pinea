//! 系统交来的链接（`pinea.exe <url>` / macOS Apple Event / `.desktop` 的 `%u`）。
//!
//! 成为默认浏览器后，每次点击别处的链接系统都会**新起一个进程**。再开一整套
//! 窗口意味着两份 GC、两个写同一份 SQLite 的实例，所以第二个进程把链接交给
//! 已经运行的实例，自己立刻退出：
//!
//! - Windows：命名管道；macOS / Linux：数据目录里的 unix socket。
//! - macOS 从 Dock / 其他应用打开链接走的是 Apple Event（不走 argv），
//!   由 `install_url_events` 注册 Carbon Apple Event 处理器收下。

use std::sync::Mutex;

/// 等待被打开的外链。启动参数、Apple Event 与后续进程转发都先进这里，再由
/// 主线程的泵线程（`shell::spawn_launch_pump`）在新标签里打开。
static QUEUE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// 启动参数里由系统交来的链接。
pub fn launch_urls() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .filter_map(|a| normalize_arg(&a.to_string_lossy()))
        .collect()
}

/// 只接受 http/https 与本地 .htm/.html 文件（注册的文件关联会传路径）。
/// 命令行开关（`-` 开头）与其它杂项一律忽略，避免把开发参数当网址搜索。
fn normalize_arg(arg: &str) -> Option<String> {
    let t = arg.trim();
    if t.is_empty() || t.starts_with('-') {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(t.to_string());
    }
    let path = std::path::Path::new(t);
    let html = matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("htm") | Some("html")
    );
    if html && path.is_file() {
        return url::Url::from_file_path(path).ok().map(|u| u.to_string());
    }
    None
}

pub fn queue(url: String) {
    if let Ok(mut q) = QUEUE.lock() {
        q.push(url);
    }
}

/// 取走当前积压的链接（泵线程每次轮询调用一次）。
pub fn take() -> Vec<String> {
    QUEUE
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// 把链接交给已运行的实例。返回 true 表示对方收下了，调用方应当直接退出。
pub fn handoff(links: &[String]) -> bool {
    if links.is_empty() {
        return false;
    }
    let payload = links.join("\n");
    #[cfg(target_os = "windows")]
    {
        win::handoff(&payload)
    }
    #[cfg(unix)]
    {
        unix::handoff(&payload)
    }
}

/// 开始接收后续进程转发的链接。只应在确认自己是唯一实例后调用。
pub fn serve() {
    #[cfg(target_os = "windows")]
    win::serve();
    #[cfg(unix)]
    unix::serve();
}

/// 让链接能在 macOS 上到达本进程（Apple Event）。其他平台无需注册。
pub fn install_url_events() {
    #[cfg(target_os = "macos")]
    apple_event::install();
}

// ---------------------------------------------------------------------------
// Windows: 命名管道
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod win {
    use super::queue;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, OPEN_EXISTING, PIPE_ACCESS_INBOUND,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
        PIPE_WAIT,
    };

    /// 每个用户一份（管道属于会话）；固定名字让第二个进程总能找回来。
    const PIPE: &str = "\\\\.\\pipe\\cn.zhangjh.pinea.launch";
    /// 一个链接远小于这个长度；读满即视为一条消息。
    const BUF: usize = 8 * 1024;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn handoff(payload: &str) -> bool {
        let name = wide(PIPE);
        for attempt in 0..2 {
            unsafe {
                let h = CreateFileW(
                    name.as_ptr(),
                    GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                );
                if h != INVALID_HANDLE_VALUE {
                    let bytes = payload.as_bytes();
                    let mut written = 0u32;
                    let ok = WriteFile(
                        h,
                        bytes.as_ptr(),
                        bytes.len() as u32,
                        &mut written,
                        std::ptr::null_mut(),
                    ) != 0
                        && written as usize == bytes.len();
                    CloseHandle(h);
                    return ok;
                }
                // 服务端正在处理上一条消息时管道是忙的，稍等后重试一次。
                if attempt == 0 && WaitNamedPipeW(name.as_ptr(), 300) == 0 {
                    return false;
                }
            }
        }
        false
    }

    pub fn serve() {
        std::thread::spawn(move || loop {
            let name = wide(PIPE);
            let h = unsafe {
                CreateNamedPipeW(
                    name.as_ptr(),
                    PIPE_ACCESS_INBOUND,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    1,
                    0,
                    BUF as u32,
                    0,
                    std::ptr::null(),
                )
            };
            if h == INVALID_HANDLE_VALUE {
                // 创建失败（极少见）时放弃单实例转发，不影响正常使用。
                eprintln!("pinea: cannot create launch pipe");
                return;
            }
            let connected = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0
                || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
            if connected {
                let mut buf = vec![0u8; BUF];
                let mut read = 0u32;
                let ok = unsafe {
                    ReadFile(
                        h,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                        &mut read,
                        std::ptr::null_mut(),
                    )
                } != 0;
                if ok && read > 0 {
                    let text = String::from_utf8_lossy(&buf[..read as usize]);
                    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                        queue(line.to_string());
                    }
                }
            }
            unsafe {
                CloseHandle(h);
            }
        });
    }
}

// ---------------------------------------------------------------------------
// macOS / Linux: 数据目录里的 unix socket
// ---------------------------------------------------------------------------

#[cfg(unix)]
mod unix {
    use super::queue;
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    /// socket 放在应用数据目录里，天然按用户隔离（同目录已有 pinea.db）。
    fn sock_path() -> Option<PathBuf> {
        let dir = crate::shell::app_data_dir();
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir.join("launch.sock"))
    }

    pub fn handoff(payload: &str) -> bool {
        let Some(path) = sock_path() else {
            return false;
        };
        match UnixStream::connect(&path) {
            Ok(mut s) => s.write_all(payload.as_bytes()).is_ok() && s.flush().is_ok(),
            Err(_) => false,
        }
    }

    pub fn serve() {
        let Some(path) = sock_path() else {
            return;
        };
        // 上次异常退出可能留下死 socket，连不上就没有人服务，直接清掉。
        let _ = std::fs::remove_file(&path);
        let Ok(listener) = UnixListener::bind(&path) else {
            eprintln!("pinea: cannot bind {}", path.display());
            return;
        };
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else {
                    continue;
                };
                let mut buf = String::new();
                if s.read_to_string(&mut buf).is_err() {
                    continue;
                }
                for line in buf.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    queue(line.to_string());
                }
            }
        });
    }
}

// ---------------------------------------------------------------------------
// macOS: Apple Event（kAEGetURL）
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod apple_event {
    use super::queue;
    use std::ffi::c_void;

    /// `kInternetEventClass` / `kAEGetURL`：都是四字符码 'GURL'。
    const INTERNET_EVENT_CLASS: u32 = u32::from_be_bytes(*b"GURL");
    const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
    /// `keyDirectObject` = '----'。
    const KEY_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
    /// `typeUTF8Text` = 'utf8'，`typeChar` = 'TEXT'。
    const TYPE_UTF8_TEXT: u32 = u32::from_be_bytes(*b"utf8");
    const TYPE_CHAR: u32 = u32::from_be_bytes(*b"TEXT");

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn AEInstallEventHandler(
            event_class: u32,
            event_id: u32,
            handler: extern "C" fn(*const c_void, *mut c_void, isize) -> i32,
            handler_refcon: isize,
            is_sys_handler: u8,
        ) -> i32;
        fn AEGetParamPtr(
            event: *const c_void,
            keyword: u32,
            desired_type: u32,
            actual_type: *mut u32,
            data: *mut c_void,
            max_size: usize,
            actual_size: *mut usize,
        ) -> i32;
    }

    fn read_text(event: *const c_void, kind: u32) -> Option<String> {
        let mut buf = [0u8; 4096];
        let mut size = 0usize;
        let status = unsafe {
            AEGetParamPtr(
                event,
                KEY_DIRECT_OBJECT,
                kind,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                &mut size,
            )
        };
        if status != 0 || size == 0 {
            return None;
        }
        let n = size.min(buf.len());
        Some(String::from_utf8_lossy(&buf[..n]).to_string())
    }

    /// GetURL 事件：系统把要打开的链接作为直接对象传进来。
    extern "C" fn on_get_url(event: *const c_void, _reply: *mut c_void, _refcon: isize) -> i32 {
        if let Some(url) = read_text(event, TYPE_UTF8_TEXT).or_else(|| read_text(event, TYPE_CHAR)) {
            let url = url.trim();
            if !url.is_empty() {
                queue(url.to_string());
            }
        }
        0 // noErr
    }

    /// 必须在主线程调用（tao 的事件循环就在主线程）。
    pub fn install() {
        let rc = unsafe { AEInstallEventHandler(INTERNET_EVENT_CLASS, GET_URL, on_get_url, 0, 0) };
        if rc != 0 {
            eprintln!("pinea: cannot install GetURL Apple Event handler ({rc})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_arg;

    #[test]
    fn accepts_http_links_and_ignores_flags() {
        assert_eq!(
            normalize_arg(" https://example.com/a?b=1 ").as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(
            normalize_arg("HTTP://example.com").as_deref(),
            Some("HTTP://example.com")
        );
        assert_eq!(normalize_arg("--inspect"), None);
        assert_eq!(normalize_arg(""), None);
        assert_eq!(normalize_arg("example.com"), None);
    }
}
