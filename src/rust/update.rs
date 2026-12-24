//! 应用内更新：检查 GitHub Releases、下载安装包、退出后替换并重启。
//!
//! - 版本检查走 Releases 的 Atom feed：无鉴权、没有 API 限流，直接读最新 tag；
//! - 安装包地址按 `.github/workflows/release.yml` 的产物命名规则确定性拼出，
//!   不需要遍历资产列表；
//! - 检查时机（启动时一次 + 每天 14:00）由 UI 定时器触发，这里只负责网络与
//!   文件操作。release 资产域名不带 CORS 头，页面里的 fetch 读不到，
//!   所以请求放在 Rust 侧；
//! - 下载完成写入 `updates/pending.json`，用户点「重启并更新」后由平台脚本
//!   等进程退出、替换安装包并重新拉起应用。

use crate::shell::{app_data_dir, runtime, Shell};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// 发布仓库：Release 与安装包都发布在这里。
const SITE_REPO: &str = "zhangjh/pinea-site";
const FEED_URL: &str = "https://github.com/zhangjh/pinea-site/releases.atom";

#[derive(Clone, Debug, Serialize)]
pub struct UpdateStatus {
    /// idle（已是最新）| checking | downloading | ready | error
    pub state: String,
    pub current: String,
    pub latest: Option<String>,
    /// 仅 downloading 状态有效，0-100。
    pub progress: u8,
    pub error: Option<String>,
}

/// `updates/pending.json`：已下载、等待重启替换的版本。
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Pending {
    version: String,
    asset: String,
}

static STATUS: Mutex<Option<UpdateStatus>> = Mutex::new(None);

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// 当前更新状态。首次读取时从 `pending.json` 恢复「已下载待重启」。
pub fn status() -> UpdateStatus {
    let mut guard = STATUS.lock().unwrap();
    guard.get_or_insert_with(initial_status).clone()
}

fn initial_status() -> UpdateStatus {
    let current = current_version().to_string();
    let mut st = UpdateStatus {
        state: "idle".into(),
        current: current.clone(),
        latest: None,
        progress: 0,
        error: None,
    };
    if let Some(p) = read_pending() {
        if is_newer(&p.version, &current) && updates_dir().join(&p.asset).is_file() {
            st.state = "ready".into();
            st.progress = 100;
            st.latest = Some(p.version);
        } else {
            // 版本已经装上了（或文件丢了）：清掉残留，避免一直挂角标。
            clear_pending();
        }
    }
    st
}

/// 修改并返回当前状态（emit 由调用方决定，保证在锁外发送）。
fn mutate(f: impl FnOnce(&mut UpdateStatus)) -> UpdateStatus {
    let mut guard = STATUS.lock().unwrap();
    let st = guard.get_or_insert_with(initial_status);
    f(st);
    st.clone()
}

fn publish(shell: &Shell, st: &UpdateStatus) {
    let _ = shell.emit("update-status", st.clone());
}

/// 检查更新；发现新版本时立即在后台开始下载（静默）。
/// 返回时的状态可能是 checking / idle / downloading / ready / error。
pub fn check(shell: &Shell) -> Result<UpdateStatus, String> {
    let cur = status();
    if cur.state == "checking" || cur.state == "downloading" {
        return Ok(cur);
    }

    publish(
        shell,
        &mutate(|s| {
            s.state = "checking".into();
            s.error = None;
        }),
    );

    let latest = match fetch_latest_tag() {
        Ok(v) => v,
        Err(e) => {
            publish(
                shell,
                &mutate(|s| {
                    s.state = "error".into();
                    s.error = Some(e.clone());
                }),
            );
            return Err(e);
        }
    };

    let current = current_version().to_string();
    if !is_newer(&latest, &current) {
        let st = mutate(|s| {
            s.state = "idle".into();
            s.latest = None;
            s.progress = 0;
            s.error = None;
        });
        clear_pending();
        publish(shell, &st);
        return Ok(st);
    }

    let asset = asset_name(&latest);
    // 上次已经下好同一个版本：直接进入「等重启」。
    if let Some(p) = read_pending() {
        if p.version == latest && updates_dir().join(&p.asset).is_file() {
            let st = mutate(|s| {
                s.state = "ready".into();
                s.progress = 100;
                s.latest = Some(latest.clone());
                s.error = None;
            });
            publish(shell, &st);
            return Ok(st);
        }
    }

    let st = mutate(|s| {
        s.state = "downloading".into();
        s.progress = 0;
        s.latest = Some(latest.clone());
        s.error = None;
    });
    publish(shell, &st);

    let sh = shell.clone();
    let (ver, asst) = (latest.clone(), asset.clone());
    runtime::spawn_blocking(move || download_and_stage(&sh, &ver, &asst));
    Ok(st)
}

/// 退出并由平台脚本替换安装包后重新拉起应用。
pub fn apply_and_restart(shell: &Shell) -> Result<(), String> {
    let pending = read_pending().ok_or_else(|| "没有已下载的更新".to_string())?;
    let staged = updates_dir().join(&pending.asset);
    if !staged.is_file() {
        return Err("更新文件不存在，请重新检查更新".into());
    }
    launch_replacer(&staged)?;
    // 给 IPC 响应留出送达页面的时间，再退出把控制权交给替换脚本。
    let sh = shell.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        sh.quit();
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// 网络
// ---------------------------------------------------------------------------

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        .build()
        .into()
}

fn fetch_latest_tag() -> Result<String, String> {
    let mut resp = http_agent()
        .get(FEED_URL)
        .header("Accept", "application/atom+xml")
        .call()
        .map_err(|e| format!("检查更新失败：{e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("读取发布信息失败：{e}"))?;
    parse_latest_tag(&body).ok_or_else(|| "无法解析发布信息".to_string())
}

/// 取 feed 中第一条正式版本的 `<link ... href=".../releases/tag/vX.Y.Z"/>`。
fn parse_latest_tag(xml: &str) -> Option<String> {
    const MARKER: &str = "/releases/tag/";
    let mut rest = xml;
    // 取第一条正式版本：预发布（含 `-`）不提示升级，跳过继续看下一条。
    while let Some(idx) = rest.find(MARKER) {
        let after = &rest[idx + MARKER.len()..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '+'))
            .unwrap_or(after.len());
        let version = after[..end].trim_start_matches('v');
        if is_stable_version(version) {
            return Some(version.to_string());
        }
        rest = &after[end..];
    }
    None
}

fn is_stable_version(version: &str) -> bool {
    !version.is_empty()
        && version.chars().all(|c| c.is_ascii_digit() || c == '.')
        && version.split('.').count() >= 2
        && normalize_version(version).is_some()
}

fn download_and_stage(shell: &Shell, version: &str, asset: &str) {
    match stage_asset(shell, version, asset) {
        Ok(()) => {
            publish(
                shell,
                &mutate(|s| {
                    s.state = "ready".into();
                    s.progress = 100;
                    s.error = None;
                }),
            );
        }
        Err(e) => {
            publish(
                shell,
                &mutate(|s| {
                    s.state = "error".into();
                    s.error = Some(e);
                }),
            );
        }
    }
}

fn stage_asset(shell: &Shell, version: &str, asset: &str) -> Result<(), String> {
    let dir = updates_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建更新目录：{e}"))?;
    let part = dir.join(format!("{asset}.part"));
    if let Err(e) = fetch_asset(shell, version, asset, &part) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    let dest = dir.join(asset);
    std::fs::rename(&part, &dest).map_err(|e| format!("保存更新文件失败：{e}"))?;
    write_pending(&Pending {
        version: version.to_string(),
        asset: asset.to_string(),
    })
}

fn fetch_asset(shell: &Shell, version: &str, asset: &str, part: &Path) -> Result<(), String> {
    let url = format!("https://github.com/{SITE_REPO}/releases/download/v{version}/{asset}");
    let mut resp = http_agent()
        .get(&url)
        .call()
        .map_err(|e| format!("下载更新失败：{e}"))?;
    let total = resp.body().content_length().unwrap_or(0);
    let mut reader = resp.body_mut().as_reader();
    let mut file = std::fs::File::create(part).map_err(|e| format!("无法写入更新文件：{e}"))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut copied: u64 = 0;
    let mut reported: u8 = 0;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("下载中断：{e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("写入更新文件失败：{e}"))?;
        copied += n as u64;
        if total > 0 {
            let pct = ((copied * 100) / total).min(99) as u8;
            if pct >= reported + 5 {
                reported = pct;
                // 进度节流：每 5% 推一次，不让 UI 事件刷屏。
                let st = mutate(|s| s.progress = pct);
                publish(shell, &st);
            }
        }
    }
    drop(file);
    // 安装包都是几 MB 以上；太小说明拿到的是错误页。
    if copied < 64 * 1024 {
        return Err("下载内容不完整，请稍后重试".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 平台安装包与版本号
// ---------------------------------------------------------------------------

fn asset_name(version: &str) -> String {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    if cfg!(target_os = "windows") {
        format!("pinea-v{version}-windows-x64.exe")
    } else if cfg!(target_os = "macos") {
        format!("pinea-v{version}-macos-{arch}.dmg")
    } else {
        format!("pinea-v{version}-linux-{arch}.tar.gz")
    }
}

fn normalize_version(v: &str) -> Option<Vec<u64>> {
    let core = v.trim().trim_start_matches('v');
    let core = core.split(['-', '+']).next().unwrap_or(core);
    let parts: Vec<u64> = core
        .split('.')
        .map(|p| p.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

fn is_newer(latest: &str, current: &str) -> bool {
    let (Some(l), Some(c)) = (normalize_version(latest), normalize_version(current)) else {
        return false;
    };
    for i in 0..l.len().max(c.len()) {
        let a = *l.get(i).unwrap_or(&0);
        let b = *c.get(i).unwrap_or(&0);
        if a != b {
            return a > b;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// 本地状态文件
// ---------------------------------------------------------------------------

fn updates_dir() -> PathBuf {
    app_data_dir().join("updates")
}

fn read_pending() -> Option<Pending> {
    let raw = std::fs::read_to_string(updates_dir().join("pending.json")).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_pending(p: &Pending) -> Result<(), String> {
    let dir = updates_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建更新目录：{e}"))?;
    let raw = serde_json::to_string(p).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("pending.json"), raw).map_err(|e| format!("无法记录更新状态：{e}"))
}

fn clear_pending() {
    let dir = updates_dir();
    let _ = std::fs::remove_file(dir.join("pending.json"));
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

// ---------------------------------------------------------------------------
// 替换安装包并重启（平台脚本在应用退出后接管）
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
fn launch_replacer(staged: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let exe = std::env::current_exe().map_err(|e| format!("找不到当前程序路径：{e}"))?;
    let script = std::env::temp_dir().join(format!("pinea-update-{}.ps1", std::process::id()));
    // 等旧进程退出 -> 覆盖同目录下的可执行文件 -> 重新拉起。
    // 覆盖失败（例如装在只读目录）时退回直接运行临时目录里的新版本。
    const BODY: &str = r#"param([int]$TargetPid, [string]$Src, [string]$Dst)
$ErrorActionPreference = 'SilentlyContinue'
Wait-Process -Id $TargetPid -Timeout 180
$started = $Src
try {
  Copy-Item -LiteralPath $Src -Destination $Dst -Force -ErrorAction Stop
  $started = $Dst
  Remove-Item -LiteralPath $Src -Force -ErrorAction SilentlyContinue
} catch {
  $started = $Src
}
Start-Process -FilePath $started
Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue
"#;
    std::fs::write(&script, BODY).map_err(|e| format!("无法写入更新脚本：{e}"))?;
    let mut cmd = std::process::Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&script)
    .arg("-TargetPid")
    .arg(std::process::id().to_string())
    .arg("-Src")
    .arg(staged)
    .arg("-Dst")
    .arg(&exe);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map_err(|e| format!("无法启动更新进程：{e}"))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn launch_replacer(staged: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("找不到当前程序路径：{e}"))?;
    let bundle = exe
        .ancestors()
        .find(|p| {
            p.extension()
                .map(|e| e.eq_ignore_ascii_case("app"))
                .unwrap_or(false)
        })
        .map(|p| p.to_path_buf())
        .ok_or_else(|| "找不到 .app 应用包路径".to_string())?;
    let script = std::env::temp_dir().join(format!("pinea-update-{}.sh", std::process::id()));
    // 挂载 dmg -> 先解到 xx.app.pinea-new -> 成功后整体替换 -> 重新打开。
    // 任一步失败（例如 /Applications 不可写）就退回打开 dmg 让用户手动拖入。
    const BODY: &str = r#"#!/bin/sh
pid="$1"
dmg="$2"
bundle="$3"
while kill -0 "$pid" 2>/dev/null; do sleep 1; done
mnt=$(mktemp -d "${TMPDIR:-/tmp}/pinea-update.XXXXXX")
if hdiutil attach "$dmg" -nobrowse -quiet -mountpoint "$mnt" >/dev/null 2>&1; then
  if rm -rf "$bundle.pinea-new" && cp -R "$mnt/Pinea.app" "$bundle.pinea-new" 2>/dev/null; then
    if rm -rf "$bundle" && mv "$bundle.pinea-new" "$bundle"; then
      hdiutil detach "$mnt" -quiet >/dev/null 2>&1
      rm -f "$dmg"
      open "$bundle"
    else
      hdiutil detach "$mnt" -quiet >/dev/null 2>&1
      open "$dmg"
    fi
  else
    hdiutil detach "$mnt" -quiet >/dev/null 2>&1
    open "$dmg"
  fi
else
  open "$dmg"
fi
rm -f "$0"
"#;
    std::fs::write(&script, BODY).map_err(|e| format!("无法写入更新脚本：{e}"))?;
    std::process::Command::new("/bin/sh")
        .arg(&script)
        .arg(std::process::id().to_string())
        .arg(staged)
        .arg(&bundle)
        .spawn()
        .map_err(|e| format!("无法启动更新进程：{e}"))?;
    Ok(())
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn launch_replacer(staged: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("找不到当前程序路径：{e}"))?;
    let script = std::env::temp_dir().join(format!("pinea-update-{}.sh", std::process::id()));
    // 解包 -> 覆盖当前可执行文件 -> 重新拉起；覆盖失败时直接运行解出来的二进制。
    const BODY: &str = r#"#!/bin/sh
pid="$1"
tarball="$2"
exe="$3"
while kill -0 "$pid" 2>/dev/null; do sleep 1; done
tmp=$(mktemp -d "${TMPDIR:-/tmp}/pinea-update.XXXXXX")
if tar -xzf "$tarball" -C "$tmp" 2>/dev/null; then
  if install -m755 "$tmp/pinea" "$exe" 2>/dev/null; then
    rm -rf "$tmp"
    rm -f "$tarball"
    "$exe" >/dev/null 2>&1 &
    rm -f "$0"
    exit 0
  fi
  "$tmp/pinea" >/dev/null 2>&1 &
fi
rm -f "$0"
"#;
    std::fs::write(&script, BODY).map_err(|e| format!("无法写入更新脚本：{e}"))?;
    std::process::Command::new("/bin/sh")
        .arg(&script)
        .arg(std::process::id().to_string())
        .arg(staged)
        .arg(&exe)
        .spawn()
        .map_err(|e| format!("无法启动更新进程：{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_latest_tag_from_feed() {
        let xml = r#"<feed><entry><id>tag:github.com,2008:Repository/1/v1.2.3</id>
<link rel="alternate" type="text/html" href="https://github.com/zhangjh/pinea-site/releases/tag/v1.2.3"/>
<title>Pinea v1.2.3</title></entry>
<entry><link rel="alternate" href="https://github.com/zhangjh/pinea-site/releases/tag/v1.1.0"/></entry></feed>"#;
        assert_eq!(parse_latest_tag(xml).as_deref(), Some("1.2.3"));
    }

    #[test]
    fn ignores_prerelease_tags() {
        let xml = r#"<link rel="alternate" href="https://github.com/zhangjh/pinea-site/releases/tag/v1.2.3-beta.1"/>"#;
        assert_eq!(parse_latest_tag(xml), None);
    }

    #[test]
    fn skips_prerelease_and_takes_next_stable() {
        let xml = r#"<link rel="alternate" href="https://github.com/zhangjh/pinea-site/releases/tag/v1.3.0-rc.1"/>
<link rel="alternate" href="https://github.com/zhangjh/pinea-site/releases/tag/v1.2.3"/>"#;
        assert_eq!(parse_latest_tag(xml).as_deref(), Some("1.2.3"));
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("1.0.10", "1.0.9"));
        assert!(is_newer("1.1", "1.0.9"));
        assert!(!is_newer("1.0.2", "1.0.2"));
        assert!(!is_newer("0.9.9", "1.0.0"));
        assert!(!is_newer("garbage", "1.0.0"));
    }

    #[test]
    fn asset_names_follow_release_artifacts() {
        let name = asset_name("1.2.3");
        if cfg!(target_os = "windows") {
            assert_eq!(name, "pinea-v1.2.3-windows-x64.exe");
        } else if cfg!(target_os = "macos") {
            assert!(name.starts_with("pinea-v1.2.3-macos-"));
            assert!(name.ends_with(".dmg"));
        } else {
            assert!(name.starts_with("pinea-v1.2.3-linux-"));
            assert!(name.ends_with(".tar.gz"));
        }
    }
}
