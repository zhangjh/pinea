//! 缓存配额：实测 WebView 数据目录占用，超配额时清理 HTTP 缓存。
//!
//! 引擎不提供「按站点缓存占用」的接口，所以这里做目录级实测：
//! - Windows：`%LOCALAPPDATA%\cn.zhangjh.pinea`（WebView2 profile 在其下的
//!   `EBWebView`，HTTP cache 在 `EBWebView\Default\Cache` 等子目录里）
//! - macOS：`~/Library/WebKit/<id>` 与 `~/Library/Caches/<id>`（WKWebsiteDataStore
//!   的磁盘缓存与网站数据）；`<id>` 取应用标识与当前可执行文件名，覆盖打包版
//!   （按 CFBundleIdentifier）与 `cargo run` 开发版（按进程名）两种布局
//! - Linux：XDG 数据目录；只统计占用，不主动清理（wry 未暴露 WebKitGTK 的
//!   `WebsiteDataManager`），因此 `SUPPORTED` 为 false
//!
//! 实测值包含整个站点数据目录（cookie、localStorage、IndexedDB、GPU/代码缓存），
//! 而清理只动 HTTP 缓存——这是有意的：清站点数据会把用户登录态一起抹掉。
//! 因此配额是「软上限」：超限时清缓存，但本地存储占满时占用不会立刻回落，
//! 面板会如实展示，并靠冷却时间避免反复无谓清理。

use crate::db::now_ms;
use crate::shell::Shell;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// 平台是否具备主动清理 HTTP 缓存的能力（Linux 只能统计）。
pub const SUPPORTED: bool = cfg!(any(target_os = "windows", target_os = "macos"));

/// 测量数据目录占用的最小间隔：目录遍历会触碰数千个文件，GC 每 4 秒一轮，
/// 没必要每轮都走一遍。
pub const MEASURE_INTERVAL_MS: i64 = 60_000;

/// 两次清理之间的冷却：清完后目录通常不会立刻缩小（引擎仍持有缓存句柄、
/// 网站数据不归缓存管），太频繁只会白耗 I/O。
pub const CLEAR_COOLDOWN_MS: i64 = 15 * 60_000;

/// 应用标识 + 当前可执行文件名（去重）。macOS 的 WebKit 目录按 bundle id 命名，
/// 开发期直接跑二进制时则按可执行文件名命名。
#[cfg(any(target_os = "macos", test))]
fn store_ids() -> Vec<String> {
    let mut ids = vec![crate::shell::APP_IDENTIFIER.to_string()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(stem) = exe.file_stem().and_then(|s| s.to_str()) {
            if !ids.iter().any(|id| id == stem) {
                ids.push(stem.to_string());
            }
        }
    }
    ids
}

/// 需要计入配额的数据目录（可能不存在，调用方按存在与否过滤）。
pub fn dirs() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
            return Vec::new();
        };
        let home = PathBuf::from(home);
        let mut out = Vec::new();
        for id in store_ids() {
            out.push(home.join("Library").join("WebKit").join(&id));
            out.push(home.join("Library").join("Caches").join(&id));
        }
        out
    }
    #[cfg(not(target_os = "macos"))]
    {
        crate::shell::webview::shared_data_dir().into_iter().collect()
    }
}

/// Recursive directory size. Symlinks are skipped: WebKit points some cache
/// entries at shared locations, and following them would double count (or
/// walk out of the profile entirely).
///
/// Sums apparent file sizes (`metadata().len()`), which on APFS can exceed the
/// blocks `du` reports (sparse / cloned files). For a soft quota the direction
/// is the safe one: it clears slightly earlier, never later.
fn dir_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                total += entry.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

/// 实测占用（MB）。目录都不存在时返回 None（首启、或引擎还没写过数据）。
pub fn usage_mb() -> Option<f64> {
    let mut total = 0u64;
    let mut found = false;
    for dir in dirs() {
        if dir.is_dir() {
            found = true;
            total += dir_bytes(&dir);
        }
    }
    found.then(|| total as f64 / 1024.0 / 1024.0)
}

/// 是否该清理：仅平台支持、占用达到配额、且已过冷却时间。
pub fn should_clear(used_mb: f64, quota_mb: u32, now: i64, last_cleared_at: i64) -> bool {
    if !SUPPORTED || quota_mb == 0 {
        return false;
    }
    used_mb >= quota_mb as f64 && now - last_cleared_at >= CLEAR_COOLDOWN_MS
}

/// 清理 HTTP 缓存；返回清理请求是否已成功发起。
pub fn clear(shell: &Shell) -> bool {
    crate::shell::webview::clear_http_cache(shell)
}

/// 手动清理结果；前端据此刷新占用统计并反馈清理条数。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearReport {
    pub engine_supported: bool,
    pub engine_dispatched: bool,
    pub history_deleted: usize,
    pub agent_tasks_deleted: usize,
}

/// 手动清理浏览器与本地记录。`since_ms = None` 表示全部；否则清理该时间点
/// （含）之后的数据。引擎侧清缓存 / Cookie / 站点存储，SQLite 侧清浏览历史与
/// Agent 任务及步骤日志。
pub fn clear_manual(
    shell: &Shell,
    cache: bool,
    site_data: bool,
    history: bool,
    agent_tasks: bool,
    since_ms: Option<i64>,
) -> Result<ClearReport, String> {
    let since_secs = since_ms.map(|ms| ms as f64 / 1000.0);
    let engine_dispatched = if cache || site_data {
        crate::shell::webview::clear_browsing_data(shell, cache, site_data, since_secs)
    } else {
        false
    };
    let (history_deleted, agent_tasks_deleted) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let h = if history {
            crate::db::clear_history_since(&core.db, since_ms)?
        } else {
            0
        };
        let a = if agent_tasks {
            crate::db::clear_agent_history(&mut core.db, since_ms)?
        } else {
            0
        };
        if engine_dispatched {
            core.cache_checked_at = 0;
            core.cache_cleared_at = now_ms();
        }
        (h, a)
    };
    Ok(ClearReport {
        engine_supported: SUPPORTED,
        engine_dispatched,
        history_deleted,
        agent_tasks_deleted,
    })
}

/// GC 每轮调用：按 `MEASURE_INTERVAL_MS` 节流地测量占用，超配额时清缓存。
pub fn tick(shell: &Shell) {
    // 1) 到点了吗？到点就先记下时间戳，避免多轮重复测量。
    let quota = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let now = now_ms();
        if now - core.cache_checked_at < MEASURE_INTERVAL_MS {
            return;
        }
        core.cache_checked_at = now;
        crate::db::load_settings(&core.db).cache_quota_mb
    };
    // 2) 目录遍历不持锁：它要读几千个文件的元数据，不能卡住 UI 快照。
    let Some(used_mb) = usage_mb() else {
        return;
    };
    let clear_now = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.cache_mb = used_mb;
        should_clear(used_mb, quota, now_ms(), core.cache_cleared_at)
    };
    if !clear_now {
        return;
    }
    let ok = clear(shell);
    eprintln!(
        "pinea: cache {} MB >= quota {} MB, HTTP cache clear {}",
        used_mb as u64,
        quota,
        if ok { "requested" } else { "unsupported on this platform" }
    );
    if ok {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.cache_cleared_at = now_ms();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_tree(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pinea-cache-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("a.bin"), vec![0u8; 1024]).unwrap();
        std::fs::write(dir.join("nested").join("b.bin"), vec![0u8; 2048]).unwrap();
        dir
    }

    #[test]
    fn dir_bytes_sums_nested_files() {
        let dir = tmp_tree("size");
        assert_eq!(dir_bytes(&dir), 3072);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dir_bytes_missing_dir_is_zero() {
        assert_eq!(dir_bytes(Path::new("/nonexistent/pinea/cache")), 0);
    }

    #[test]
    fn should_clear_respects_quota_and_cooldown() {
        let now = 10_000_000_000i64;
        // 未超配额
        assert!(!should_clear(512.0, 1024, now, 0));
        // 刚好达到配额 → 清理（平台支持时）
        assert_eq!(should_clear(1024.0, 1024, now, 0), SUPPORTED);
        // 冷却期内不重复清理
        assert!(!should_clear(4096.0, 1024, now, now - CLEAR_COOLDOWN_MS + 1000));
        // 冷却结束
        assert_eq!(
            should_clear(4096.0, 1024, now, now - CLEAR_COOLDOWN_MS),
            SUPPORTED
        );
        // 配额为 0 视为未启用
        assert!(!should_clear(4096.0, 0, now, 0));
    }

    #[test]
    fn store_ids_cover_bundle_and_binary_names() {
        let ids = store_ids();
        assert!(ids.iter().any(|id| id == crate::shell::APP_IDENTIFIER));
        assert!(ids.len() <= 2);
    }
}
