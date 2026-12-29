//! 一次性导入本机 Chrome 的书签与历史（P0-1）。
//!
//! Chrome 把书签存为 JSON（`Bookmarks`，新版也可能只写账号书签
//! `AccountBookmarks`），历史存为 SQLite（`History`），
//! 都位于各自 profile 目录下。导入是单向的：松针只读 Chrome 的文件，
//! 绝不回写。Chrome 运行时历史库处于打开状态，所以先复制到临时目录再读。
//!
//! 展示落点（见 `docs/remaining-tasks.md`）：
//! * 书签 → 当前普通工作区「收藏」分组里的 `retained = 1`、`state = 'archived'`
//!   节点，与 Ctrl+D 收藏同一条落盘路径；
//! * 历史 → 直接写 `history` 表，走既有历史面板、`Ctrl+K` 与地址栏建议，
//!   按 `history_days` 裁剪。

use crate::db::{self, domain_of, new_id, normalize_url};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Chrome 时间戳是「1601-01-01 UTC 起的微秒数」，这是到 Unix 纪元的毫秒偏移。
const CHROME_EPOCH_OFFSET_MS: i64 = 11_644_473_600_000;
/// 单次导入的历史访问上限：Chrome 历史可能横跨数年，松针自己的历史表也有
/// 20 万行硬上限，这里先按最近访问截断，避免长时间占用数据库。
const MAX_IMPORT_VISITS: i64 = 100_000;

#[derive(Serialize, Clone, Debug, Default)]
pub struct Probe {
    pub found: bool,
    /// 找到的 Chrome profile 目录数（Default / Profile N）。
    pub profiles: usize,
    /// 可导入书签条数（只读 Bookmarks JSON，不碰历史库）。
    pub bookmarks: usize,
    /// 存在的 Chrome 用户数据根目录，供设置页提示用。
    pub roots: Vec<String>,
    /// 系统拒绝了目录读取（macOS TCC 需要「完全磁盘访问权限」）。
    pub denied: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Report {
    pub profiles: usize,
    pub bookmarks: usize,
    pub skipped_bookmarks: usize,
    /// 旧版本导入的 http 书签在重新导入时就地升级为 https 的条数。
    pub upgraded_bookmarks: usize,
    pub history: usize,
    pub skipped_history: usize,
    /// 读取失败的来源说明（文件被占用、JSON 损坏等），UI 会单独提示。
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Bookmark {
    pub name: String,
    pub url: String,
    /// 从书签栏根到所属文件夹的目录名（不含根），用于在收藏分组重建层级。
    pub folders: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Unix 毫秒。
    pub visited_at: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Collected {
    pub profiles: usize,
    pub bookmarks: Vec<Bookmark>,
    pub visits: Vec<Visit>,
    pub denied: bool,
    pub warnings: Vec<String>,
}

/// Chrome 用户数据目录的三平台候选路径（只含稳定版 Chrome）。
pub fn chrome_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = home_dir() {
            roots.push(home.join("Library/Application Support/Google/Chrome"));
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(local).join("Google/Chrome/User Data"));
        } else if let Some(home) = home_dir() {
            roots.push(home.join("AppData/Local/Google/Chrome/User Data"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join(".config")));
        if let Some(config) = config {
            roots.push(config.join("google-chrome"));
            roots.push(config.join("chromium"));
        }
    }
    roots
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// 列出根目录下真正含书签或历史的 profile 目录，`Default` 排在最前。
/// 读取被系统拒绝时把 IO 错误抛给调用方，用于区分「没装 Chrome」和「无权限」。
fn profile_dirs(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    let entries = std::fs::read_dir(root)?;
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name != "Default" && !name.starts_with("Profile ") {
                return None;
            }
            let dir = e.path();
            if dir.join("Bookmarks").is_file() || dir.join("History").is_file() {
                Some(dir)
            } else {
                None
            }
        })
        .collect();
    dirs.sort_by_key(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        (name != "Default", name)
    });
    Ok(dirs)
}

/// 设置页打开时的轻量探测：只统计书签，不复制历史库。
pub fn probe() -> Probe {
    let mut out = Probe::default();
    for root in chrome_roots() {
        match std::fs::read_dir(&root) {
            Ok(_) => out.roots.push(root.display().to_string()),
            Err(e) => {
                // macOS 会把 Chrome 的数据目录纳入 TCC；无权限与未安装必须区分。
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    out.denied = true;
                }
                continue;
            }
        }
        match profile_dirs(&root) {
            Ok(dirs) => {
                for dir in dirs {
                    out.profiles += 1;
                    out.bookmarks += read_profile_bookmarks(&dir, &mut Vec::new()).len();
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => out.denied = true,
            Err(_) => {}
        }
    }
    out.found = out.profiles > 0;
    out
}

/// 读取所有 profile 的书签与保留期内的历史。`cutoff_ms` 为 0 表示不裁历史。
pub fn collect(cutoff_ms: i64) -> Collected {
    let mut out = Collected::default();
    for root in chrome_roots() {
        match std::fs::read_dir(&root) {
            Ok(_) => {}
            Err(e) => {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    out.denied = true;
                }
                continue;
            }
        }
        let Ok(dirs) = profile_dirs(&root) else {
            continue;
        };
        for dir in dirs {
            out.profiles += 1;
            let list = read_profile_bookmarks(&dir, &mut out.warnings);
            out.bookmarks.extend(list);
            let hist = dir.join("History");
            if hist.is_file() {
                match read_visits(&hist, cutoff_ms) {
                    Ok(list) => out.visits.extend(list),
                    Err(e) => out.warnings.push(e),
                }
            }
        }
    }
    out
}

fn read_bookmarks(path: &Path) -> Result<Vec<Bookmark>, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
    let v = serde_json::from_str::<serde_json::Value>(&raw)
        .map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
    Ok(parse_bookmarks_value(&v))
}

/// 读取一个 profile 的书签：本地 `Bookmarks` 与账号书签 `AccountBookmarks`
/// 都读（新版 Chrome 可能只写账号文件），都为空时才用 `Bookmarks.bak` 兜底。
fn read_profile_bookmarks(dir: &Path, warnings: &mut Vec<String>) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut merge = |path: &Path, out: &mut Vec<Bookmark>, warnings: &mut Vec<String>| {
        if !path.is_file() {
            return;
        }
        match read_bookmarks(path) {
            Ok(list) => {
                for b in list {
                    let norm = normalize_url(&b.url);
                    if norm.is_empty() || !seen.insert(norm) {
                        continue;
                    }
                    out.push(b);
                }
            }
            Err(e) => warnings.push(e),
        }
    };
    merge(&dir.join("Bookmarks"), &mut out, warnings);
    merge(&dir.join("AccountBookmarks"), &mut out, warnings);
    if out.is_empty() {
        merge(&dir.join("Bookmarks.bak"), &mut out, warnings);
    }
    out
}

fn parse_bookmarks_value(v: &serde_json::Value) -> Vec<Bookmark> {
    let mut out = Vec::new();
    if let Some(roots) = v.get("roots").and_then(|r| r.as_object()) {
        for root in roots.values() {
            let Some(children) = root.get("children").and_then(|c| c.as_array()) else {
                continue;
            };
            for child in children {
                collect_bookmarks(child, &mut Vec::new(), &mut out);
            }
        }
    }
    out
}

/// 递归收集 `roots.{bookmark_bar,other,synced}` 下的所有 URL 条目，并保留
/// 它所在的文件夹路径（根节点本身不算一层），供收藏分组重建书签目录。
/// 书签 URL 补全：Chrome 导出的书签偶尔缺少协议前缀，补全时优先 https
/// （http 只用于本机地址），并丢弃 `javascript:` / `chrome://` 等不可导航目标。
fn complete_bookmark_url(raw: &str) -> Option<String> {
    let v = raw.trim();
    if v.is_empty() {
        return None;
    }
    let lower = v.to_ascii_lowercase();
    if lower.starts_with("https://") {
        return Some(v.to_string());
    }
    if lower.starts_with("http://") {
        let rest = &v[7..];
        // 书签导入按 HTTPS-first 处理：公网域名统一升级为 https，避免旧书签
        // 因 http 被站点拒绝；本机地址、IP 与带显式端口的地址保持 http。
        let host_port = rest.split('/').next().unwrap_or(rest);
        let host = host_port.split(':').next().unwrap_or(host_port);
        let has_port = host_port.contains(':');
        let is_ip = host.chars().all(|c| c.is_ascii_digit() || c == '.')
            && host.matches('.').count() == 3;
        let is_local = host.eq_ignore_ascii_case("localhost")
            || host.ends_with(".local")
            || host == "0.0.0.0";
        if !has_port && !is_ip && !is_local && host.contains('.') {
            return Some(format!("https://{rest}"));
        }
        return Some(v.to_string());
    }
    if let Some(rest) = v.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    if v.contains(char::is_whitespace) {
        return None;
    }
    let host_part = v.split('/').next().unwrap_or(v);
    let host = host_part.split(':').next().unwrap_or(host_part);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let is_local = host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || host == "::1"
        || host == "0.0.0.0";
    let looks_like_host = !host.is_empty()
        && (host.contains('.') || is_local)
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' || c == ':');
    if !looks_like_host {
        return None;
    }
    Some(format!("{}{v}", if is_local { "http://" } else { "https://" }))
}

/// 只保留可直接打开的 http/https 页面。
#[cfg(test)]
pub(crate) fn parse_bookmarks(raw: &str) -> Vec<Bookmark> {
    serde_json::from_str::<serde_json::Value>(raw)
        .map(|v| parse_bookmarks_value(&v))
        .unwrap_or_default()
}

/// 解析 Chrome「导出书签」生成的 Netscape Bookmark HTML。
///
/// 本机没装 Chrome（或读不到其数据目录）时，用户仍可导入这个文件。
/// 只保留 http/https 链接，文件夹层级与 `parse_bookmarks` 的输出保持一致；
/// 顶层「书签栏 / 其他书签」包装层会被跳过，和直读 Chrome 时的口径一致。
pub(crate) fn parse_bookmark_html(html: &str) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let mut stack: Vec<Option<String>> = Vec::new();
    let mut pending: Option<String> = None;
    let mut i = 0;
    while let Some(rel) = html[i..].find('<') {
        let start = i + rel;
        let Some(gt) = html[start..].find('>') else {
            break;
        };
        let end = start + gt;
        let tag = html[start + 1..end].trim();
        let lower = tag.to_ascii_lowercase();
        let name = lower.split_whitespace().next().unwrap_or("");
        match name {
            "h3" => {
                let (text, next) = read_tag_text(html, end + 1);
                pending = Some(decode_entities(text.trim()));
                i = next;
                continue;
            }
            "a" => {
                let (text, next) = read_tag_text(html, end + 1);
                if let Some(href) = attr_value(tag, "href") {
                    let raw = decode_entities(href.trim());
                    if let Some(url) = complete_bookmark_url(&raw) {
                        let folders = stack.iter().flatten().cloned().collect();
                        out.push(Bookmark {
                            name: decode_entities(text.trim()),
                            url,
                            folders,
                        });
                    }
                }
                i = next;
                continue;
            }
            "dt" => {
                // 空文件夹没有后续 DL，避免把名字误挂到下一个文件夹。
                pending = None;
            }
            "dl" => {
                let folder = pending.take().filter(|n| !n.is_empty());
                // 第一层 DL 是导出文件的外壳，它下面的一级 H3 是 Chrome 根目录，
                // 都只当容器，不进入书签路径。
                stack.push(if stack.len() <= 1 { None } else { folder });
            }
            "/dl" => {
                stack.pop();
            }
            _ => {}
        }
        i = end + 1;
    }
    out
}

/// 读取当前标签的文本内容直到下一个 `<`，返回 (文本, 继续扫描位置)。
fn read_tag_text(html: &str, from: usize) -> (String, usize) {
    let Some(rel) = html[from..].find('<') else {
        return (html[from..].to_string(), html.len());
    };
    let close = from + rel;
    let end = html[close..]
        .find('>')
        .map(|g| close + g + 1)
        .unwrap_or(html.len());
    (html[from..close].to_string(), end)
}

/// 从标签文本里取属性值，属性名大小写不敏感，支持单双引号。
fn attr_value(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let mut idx = 0;
    while let Some(p) = lower[idx..].find(&needle) {
        let at = idx + p + needle.len();
        let rest = &tag[at..];
        let quote = rest.chars().next()?;
        if quote == '"' || quote == '\'' {
            let end = rest[1..].find(quote)?;
            return Some(rest[1..1 + end].to_string());
        }
        idx = at;
    }
    None
}

fn decode_entities(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn collect_bookmarks(node: &serde_json::Value, path: &mut Vec<String>, out: &mut Vec<Bookmark>) {
    if node.get("type").and_then(|t| t.as_str()) == Some("url") {
        let raw = node.get("url").and_then(|u| u.as_str()).unwrap_or("").trim();
        let Some(url) = complete_bookmark_url(raw) else {
            return;
        };
        let name = node.get("name").and_then(|n| n.as_str()).unwrap_or("").trim();
        out.push(Bookmark {
            name: name.to_string(),
            url,
            folders: path.clone(),
        });
        return;
    }
    let Some(children) = node.get("children").and_then(|c| c.as_array()) else {
        return;
    };
    let name = node.get("name").and_then(|n| n.as_str()).unwrap_or("").trim();
    let pushed = !name.is_empty();
    if pushed {
        path.push(name.to_string());
    }
    for child in children {
        collect_bookmarks(child, path, out);
    }
    if pushed {
        path.pop();
    }
}

/// 当前可执行文件所在的 `.app`；`cargo run` 的裸二进制没有 TCC 身份，返回 `None`。
#[cfg(target_os = "macos")]
fn current_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // <Pinea.app>/Contents/MacOS/pinea → <Pinea.app>
    let bundle = exe.parent()?.parent()?.parent()?;
    if bundle.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) {
        Some(bundle.to_path_buf())
    } else {
        None
    }
}

/// 读出 `.app` 的 designated requirement。
#[cfg(target_os = "macos")]
fn designated_requirement(bundle: &Path) -> Option<String> {
    let out = std::process::Command::new("/usr/bin/codesign")
        .args(["-d", "-r-"])
        .arg(bundle)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let req = text
        .lines()
        .find_map(|l| l.split_once("designated =>"))?
        .1
        .trim();
    if req.is_empty() {
        None
    } else {
        Some(req.to_string())
    }
}

/// macOS 把「完全磁盘访问权限」这类 TCC 授权绑定在应用的 designated requirement
/// 上：ad-hoc 签名的要求就是可执行文件的 cdhash，每次打包都会变，于是旧授权
/// 会退化成「开关仍亮、实际不生效」，用户完全看不出来。这里比对记录下来的签名
/// 要求，一旦变了就说明系统里那条授权已经不会再匹配，先清掉，让用户重新添加
/// 一次（而不是面对一个看起来已授权、却始终读不到数据的开关）。
///
/// 用本地证书签名（见 `scripts/package-macos.mjs`）后要求是
/// `identifier + 证书`，跨版本不变，这个清理就不会再触发。
#[cfg(target_os = "macos")]
pub fn reset_stale_tcc_on_upgrade(conn: &Connection) {
    let Some(bundle) = current_app_bundle() else {
        return;
    };
    let Some(req) = designated_requirement(&bundle) else {
        return;
    };
    const KEY: &str = "tcc_signature_requirement";
    if db::get_setting(conn, KEY).as_deref() == Some(req.as_str()) {
        return;
    }
    // 旧记录（含首次升级到本机制之前留下的 ad-hoc 授权）对新包一律不匹配。
    let _ = std::process::Command::new("/usr/bin/tccutil")
        .args(["reset", "SystemPolicyAllFiles", crate::shell::defaultbrowser::APP_BUNDLE_ID])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let _ = db::set_setting(conn, KEY, &req);
}

/// Chrome 微秒时间戳 → Unix 毫秒。
pub(crate) fn chrome_time_to_ms(micros: i64) -> i64 {
    if micros <= CHROME_EPOCH_OFFSET_MS * 1000 {
        return 0;
    }
    micros / 1000 - CHROME_EPOCH_OFFSET_MS
}

/// 复制历史库到临时目录后读取；Chrome 正在运行时主库被占用，直接打开会失败。
fn read_visits(path: &Path, cutoff_ms: i64) -> Result<Vec<Visit>, String> {
    let tag = format!("pinea-chrome-{}-{}", std::process::id(), db::now_ms());
    let dir = std::env::temp_dir().join(tag);
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let copy = dir.join("History");
    if let Err(e) = std::fs::copy(path, &copy) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("复制 {} 失败：{e}", path.display()));
    }
    for suffix in ["-journal", "-wal", "-shm"] {
        let src = PathBuf::from(format!("{}{}", path.display(), suffix));
        if src.is_file() {
            let _ = std::fs::copy(&src, dir.join(format!("History{suffix}")));
        }
    }
    let visits = read_visits_copy(&copy, cutoff_ms);
    let _ = std::fs::remove_dir_all(&dir);
    visits
}

fn read_visits_copy(path: &Path, cutoff_ms: i64) -> Result<Vec<Visit>, String> {
    // 用可写模式打开临时副本：Chrome 可能留下热 journal，只读模式无法回滚
    // 会直接报错，导致整段历史被静默跳过。
    let conn = Connection::open(path).map_err(|e| format!("打开 Chrome 历史库失败：{e}"))?;
    let cutoff_micros = if cutoff_ms <= 0 {
        0
    } else {
        (cutoff_ms + CHROME_EPOCH_OFFSET_MS) * 1000
    };
    let mut stmt = conn
        .prepare(
            // visits.url 是指向 urls.id 的外键（INTEGER），真正的 URL 在 urls.url。
            "SELECT u.url, COALESCE(u.title, ''), v.visit_time
             FROM visits v JOIN urls u ON u.id = v.url
             WHERE u.hidden = 0 AND v.visit_time > ?1
             ORDER BY v.visit_time DESC LIMIT ?2",
        )
        .map_err(|e| format!("读取 Chrome 历史失败：{e}"))?;
    let rows = stmt
        .query_map(params![cutoff_micros, MAX_IMPORT_VISITS], |r| {
            Ok(Visit {
                url: r.get::<_, String>(0)?,
                title: r.get::<_, String>(1)?,
                visited_at: chrome_time_to_ms(r.get::<_, i64>(2)?),
            })
        })
        .map_err(|e| format!("查询 Chrome 历史失败：{e}"))?;
    let mut out = Vec::new();
    for row in rows {
        let row = row.map_err(|e| format!("读取 Chrome 历史行失败：{e}"))?;
        if row.visited_at <= 0 {
            continue;
        }
        if !(row.url.starts_with("http://") || row.url.starts_with("https://")) {
            continue;
        }
        out.push(row);
    }
    Ok(out)
}

/// 把收集到的数据写入数据库。调用方需保证当前不是无痕工作区。
///
/// 书签去重键复用 `workspace_id + profile='default' + norm_url + retained=1`；
/// 历史按 `(url, visited_at)` 精确去重，并绕过 `record_history` 的 30 分钟合并
/// 窗口，保证一次性导入的访问时间原样落库。
pub fn write(
    conn: &Connection,
    workspace_id: &str,
    collected: &Collected,
    cutoff_ms: i64,
    now: i64,
    history_days: u32,
) -> Result<Report, String> {
    let bookmarks_group = db::bookmarks_group_id(conn, workspace_id)
        .or_else(|| db::archive_group_id(conn, workspace_id))
        .or_else(|| db::inbox_group_id(conn, workspace_id))
        .ok_or_else(|| "找不到收藏分组".to_string())?;
    let mut report = Report {
        profiles: collected.profiles,
        warnings: collected.warnings.clone(),
        ..Default::default()
    };

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    // --- 书签：保留 Chrome 文件夹层级，落在收藏分组 ---
    let mut seen: HashSet<String> = HashSet::new();
    {
        let mut stmt = tx
            .prepare(
                "SELECT norm_url FROM nodes
                 WHERE workspace_id = ?1 AND profile = 'default' AND retained = 1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![workspace_id], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            seen.insert(row);
        }
    }
    // 收藏分组已有的目录节点，键为 (父目录 id, 名称)，保证重复导入幂等。
    let mut folders: HashMap<(Option<String>, String), String> = HashMap::new();
    {
        let mut stmt = tx
            .prepare(
                "SELECT id, parent_id, title FROM nodes
                 WHERE workspace_id = ?1 AND group_id = ?2 AND kind = 'folder'",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![workspace_id, bookmarks_group], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            folders.insert((row.1, row.2), row.0);
        }
    }
    {
        let mut insert_folder = tx
            .prepare(
                "INSERT INTO nodes
                 (id, workspace_id, group_id, parent_id, url, norm_url, title, state, pinned,
                  retained, zoom, profile, url_seq, url_idx, created_at, accessed_at,
                  archived_at, scroll_y, visit_count, kind, collapsed)
                 VALUES (?1, ?2, ?3, ?4, '', '', ?5, 'archived', 0, 0, 1.0, 'default', '[]', 0,
                         ?6, ?6, ?6, 0, 0, 'folder', 0)",
            )
            .map_err(|e| e.to_string())?;
        let mut insert = tx
            .prepare(
                "INSERT INTO nodes
                 (id, workspace_id, group_id, parent_id, url, norm_url, title, state, pinned,
                  retained, zoom, profile, url_seq, url_idx, created_at, accessed_at,
                  archived_at, scroll_y, visit_count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'archived', 0, 1, 1.0, 'default', ?8, 0,
                         ?9, ?9, ?9, 0, 1)",
            )
            .map_err(|e| e.to_string())?;
        for bm in &collected.bookmarks {
            let norm = normalize_url(&bm.url);
            if norm.is_empty() {
                report.skipped_bookmarks += 1;
                continue;
            }
            let lower = bm.url.to_ascii_lowercase();
            let is_https = lower.starts_with("https://");
            let is_http = lower.starts_with("http://");
            // 同一地址的另一种协议版本，用于把旧版本补成 http:// 的书签升级。
            let alt = if is_https {
                Some(normalize_url(&format!("http://{}", &bm.url[8..])))
            } else if is_http {
                Some(normalize_url(&format!("https://{}", &bm.url[7..])))
            } else {
                None
            };
            if seen.contains(&norm) {
                // 之前的版本可能同时留下了 http 与 https 两条重复记录：
                // 已经存在 https 时，清掉同地址的旧 http 节点。
                let cleaned = if is_https {
                    alt.as_ref().filter(|a| seen.contains(*a)).map_or(0, |a| {
                        tx.execute(
                            "DELETE FROM nodes
                             WHERE workspace_id = ?1 AND profile = 'default' AND retained = 1
                               AND norm_url = ?2 AND url LIKE 'http://%'",
                            params![workspace_id, a],
                        )
                        .unwrap_or(0)
                    })
                } else {
                    0
                };
                if cleaned > 0 {
                    report.upgraded_bookmarks += cleaned;
                } else {
                    report.skipped_bookmarks += 1;
                }
                continue;
            }
            if let Some(alt) = alt.filter(|a| seen.contains(a)) {
                let existing: Option<(String, String)> = tx
                    .query_row(
                        "SELECT id, url FROM nodes
                         WHERE workspace_id = ?1 AND profile = 'default' AND retained = 1
                           AND norm_url = ?2 LIMIT 1",
                        params![workspace_id, alt],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .ok();
                match existing {
                    Some((id, old_url)) if is_https => {
                        if old_url.starts_with("http://") {
                            tx.execute(
                                "UPDATE nodes SET url = ?1, norm_url = ?2 WHERE id = ?3",
                                params![bm.url, norm, id],
                            )
                            .map_err(|e| e.to_string())?;
                            report.upgraded_bookmarks += 1;
                        } else {
                            report.skipped_bookmarks += 1;
                        }
                        continue;
                    }
                    // 已有 https 版本，新的 http 版本不再降级写入。
                    Some(_) if is_http => {
                        report.skipped_bookmarks += 1;
                        continue;
                    }
                    _ => {}
                }
            }
            seen.insert(norm.clone());
            // 先确保路径上的目录存在，再把书签挂到最深一层。
            let mut parent: Option<String> = None;
            for name in &bm.folders {
                if name.trim().is_empty() {
                    continue;
                }
                let key = (parent.clone(), name.clone());
                let fid = match folders.get(&key) {
                    Some(id) => id.clone(),
                    None => {
                        let fid = new_id("n");
                        insert_folder
                            .execute(params![fid, workspace_id, bookmarks_group, parent, name, now])
                            .map_err(|e| e.to_string())?;
                        folders.insert(key, fid.clone());
                        fid
                    }
                };
                parent = Some(fid);
            }
            let title = if bm.name.is_empty() {
                domain_of(&bm.url)
            } else {
                bm.name.clone()
            };
            let seq = serde_json::to_string(&vec![bm.url.clone()]).unwrap_or_else(|_| "[]".into());
            insert
                .execute(params![
                    new_id("n"),
                    workspace_id,
                    bookmarks_group,
                    parent,
                    bm.url,
                    norm,
                    title,
                    seq,
                    now
                ])
                .map_err(|e| e.to_string())?;
            report.bookmarks += 1;
        }
    }

    // --- 历史：直接插入，不做合并窗口 ---
    let mut seen_visits: HashSet<(String, i64)> = HashSet::new();
    {
        let mut insert = tx
            .prepare(
                "INSERT INTO history (url, title, visited_at, norm_url, domain)
                 SELECT ?1, ?2, ?3, ?4, ?5
                 WHERE NOT EXISTS (SELECT 1 FROM history WHERE norm_url = ?4 AND visited_at = ?3)",
            )
            .map_err(|e| e.to_string())?;
        for v in &collected.visits {
            if v.visited_at <= 0 || (cutoff_ms > 0 && v.visited_at < cutoff_ms) {
                report.skipped_history += 1;
                continue;
            }
            let norm = normalize_url(&v.url);
            if norm.is_empty() || !seen_visits.insert((norm.clone(), v.visited_at)) {
                report.skipped_history += 1;
                continue;
            }
            let n = insert
                .execute(params![v.url, v.title, v.visited_at, norm, domain_of(&v.url)])
                .map_err(|e| e.to_string())?;
            if n > 0 {
                report.history += 1;
            } else {
                report.skipped_history += 1;
            }
        }
    }

    tx.commit().map_err(|e| e.to_string())?;
    db::prune_history(conn, history_days);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        crate::db::open(Path::new(":memory:")).unwrap()
    }

    fn workspace(conn: &Connection) -> String {
        conn.query_row(
            "SELECT id FROM workspaces ORDER BY sort ASC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap()
    }

    #[test]
    fn bookmark_html_keeps_folders_and_skips_chrome_roots() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1" PERSONAL_TOOLBAR_FOLDER="true">书签栏</H3>
    <DL><p>
        <DT><A HREF="https://www.rust-lang.org/" ADD_DATE="2">Rust &amp; Cargo</A>
        <DT><H3 ADD_DATE="3">技术</H3>
        <DL><p>
            <DT><H3>前端</H3>
            <DL><p>
                <DT><A HREF="https://react.dev/">React</A>
                <DT><A HREF="javascript:alert(1)">Bad</A>
            </DL><p>
        </DL><p>
    </DL><p>
    <DT><H3>其他书签</H3>
    <DL><p>
        <DT><A HREF="https://zh.wikipedia.org/wiki/a">Wiki</A>
    </DL><p>
</DL><p>
"#;
        let out = parse_bookmark_html(html);
        let urls: Vec<&str> = out.iter().map(|b| b.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "https://www.rust-lang.org/",
                "https://react.dev/",
                "https://zh.wikipedia.org/wiki/a"
            ]
        );
        assert!(out[0].folders.is_empty());
        assert_eq!(out[0].name, "Rust & Cargo");
        assert_eq!(out[1].folders, vec!["技术".to_string(), "前端".to_string()]);
        assert!(out[2].folders.is_empty());
    }

    #[test]
    fn bookmark_html_without_links_is_empty() {
        assert!(parse_bookmark_html("<H1>Bookmarks</H1>").is_empty());
        assert!(parse_bookmark_html("not html").is_empty());
    }

    #[test]
    fn chrome_time_is_converted_from_1601_microseconds() {
        assert_eq!(chrome_time_to_ms(0), 0);
        assert_eq!(chrome_time_to_ms(CHROME_EPOCH_OFFSET_MS * 1000), 0);
        assert_eq!(
            chrome_time_to_ms(CHROME_EPOCH_OFFSET_MS * 1000 + 1_000_000),
            1_000
        );
        // 2023-11-14T22:13:20Z（Unix 毫秒 1_700_000_000_000）。
        assert_eq!(
            chrome_time_to_ms(13_344_473_600_000_000),
            1_700_000_000_000
        );
    }

    #[test]
    fn bookmark_urls_without_scheme_default_to_https() {
        let raw = r#"{
          "roots": {
            "bookmark_bar": {"type": "folder", "children": [
              {"type": "url", "name": "A", "url": "www.example.com/x"},
              {"type": "url", "name": "B", "url": "localhost:3000/"},
              {"type": "url", "name": "C", "url": "//cdn.example.com/a"},
              {"type": "url", "name": "D", "url": "chrome://settings"}
            ]}
          }
        }"#;
        let out = parse_bookmarks(raw);
        let urls: Vec<&str> = out.iter().map(|b| b.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "https://www.example.com/x",
                "http://localhost:3000/",
                "https://cdn.example.com/a"
            ]
        );

        let html = r#"<DL><DT><A HREF="example.com/page">E</A></DL>"#;
        let out = parse_bookmark_html(html);
        assert_eq!(out[0].url, "https://example.com/page");
    }

    #[test]
    fn bookmark_json_collects_urls_from_all_roots() {
        let raw = r#"{
          "roots": {
            "bookmark_bar": {
              "type": "folder",
              "children": [
                {"type": "url", "name": "Rust", "url": "https://www.rust-lang.org/"},
                {"type": "folder", "name": "开发", "children": [
                  {"type": "folder", "name": "前端", "children": [
                    {"type": "url", "name": "", "url": "http://example.com/a"}
                  ]}
                ]}
              ]
            },
            "other": {"type": "folder", "children": [
              {"type": "url", "name": "Script", "url": "javascript:alert(1)"},
              {"type": "url", "name": "空白", "url": "   "}
            ]},
            "synced": {"type": "folder", "children": [
              {"type": "url", "name": "Wiki", "url": "https://zh.wikipedia.org/wiki/a"}
            ]}
          }
        }"#;
        let out = parse_bookmarks(raw);
        let urls: Vec<&str> = out.iter().map(|b| b.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "https://www.rust-lang.org/",
                "https://example.com/a",
                "https://zh.wikipedia.org/wiki/a"
            ]
        );
        // Chrome 根（书签栏/其他书签）不算一层，只有真正的子文件夹进入路径。
        assert!(out[0].folders.is_empty());
        assert_eq!(out[1].folders, vec!["开发".to_string(), "前端".to_string()]);
        assert_eq!(out[1].name, "");
        assert!(out[2].folders.is_empty());
    }

    #[test]
    fn malformed_bookmark_json_is_ignored() {
        assert!(parse_bookmarks("not json").is_empty());
        assert!(parse_bookmarks("{}").is_empty());
        assert!(parse_bookmarks(r#"{"roots": []}"#).is_empty());
    }

    #[test]
    fn account_bookmarks_fill_in_when_local_bookmarks_missing() {
        let dir = std::env::temp_dir().join(format!(
            "pinea-bookmarks-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("AccountBookmarks"),
            r#"{"roots":{"bookmark_bar":{"type":"folder","name":"书签栏","children":[
                {"type":"url","name":"React","url":"https://react.dev/"}
            ]}}}"#,
        )
        .unwrap();
        let mut warnings = Vec::new();
        let out = read_profile_bookmarks(&dir, &mut warnings);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].url, "https://react.dev/");
        assert!(warnings.is_empty());

        // 本地 Bookmarks 与账号书签同时存在时合并去重。
        std::fs::write(
            dir.join("Bookmarks"),
            r#"{"roots":{"bookmark_bar":{"type":"folder","name":"书签栏","children":[
                {"type":"url","name":"React","url":"https://react.dev/"},
                {"type":"url","name":"Rust","url":"https://www.rust-lang.org/"}
            ]}}}"#,
        )
        .unwrap();
        let out = read_profile_bookmarks(&dir, &mut warnings);
        assert_eq!(out.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reimport_cleans_legacy_http_duplicate_when_https_exists() {
        let conn = mem();
        let ws = workspace(&conn);
        let now = db::now_ms();
        let http = Collected {
            profiles: 1,
            denied: false,
            warnings: Vec::new(),
            bookmarks: vec![Bookmark {
                name: "Example".into(),
                url: "http://example.com/a".into(),
                folders: Vec::new(),
            }],
            visits: Vec::new(),
        };
        write(&conn, &ws, &http, 0, now, 180).unwrap();
        // 模拟旧版本升级时留下的重复：同一地址同时有 http 与 https 两条。
        conn.execute(
            "INSERT INTO nodes
             (id, workspace_id, group_id, parent_id, url, norm_url, title, state, pinned,
              retained, zoom, profile, url_seq, url_idx, created_at, accessed_at,
              archived_at, scroll_y, visit_count, kind, collapsed)
             SELECT 'legacy-https', workspace_id, group_id, parent_id,
                    'https://example.com/a', 'https://example.com/a', title, state, pinned,
                    retained, zoom, profile, url_seq, url_idx, created_at, accessed_at,
                    archived_at, scroll_y, visit_count, kind, collapsed
             FROM nodes WHERE url = 'http://example.com/a'",
            [],
        )
        .unwrap();

        let https = Collected {
            profiles: 1,
            denied: false,
            warnings: Vec::new(),
            bookmarks: vec![Bookmark {
                name: "Example".into(),
                url: "https://example.com/a".into(),
                folders: Vec::new(),
            }],
            visits: Vec::new(),
        };
        let report = write(&conn, &ws, &https, 0, now, 180).unwrap();
        assert_eq!(report.upgraded_bookmarks, 1);
        let urls: Vec<String> = conn
            .prepare(
                "SELECT url FROM nodes WHERE workspace_id = ?1 AND retained = 1 ORDER BY url",
            )
            .unwrap()
            .query_map(params![ws], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(urls, vec!["https://example.com/a".to_string()]);
    }

    #[test]
    fn reimport_upgrades_http_bookmarks_to_https() {
        let conn = mem();
        let ws = workspace(&conn);
        let now = db::now_ms();
        let http = Collected {
            profiles: 1,
            denied: false,
            warnings: Vec::new(),
            bookmarks: vec![Bookmark {
                name: "Example".into(),
                url: "http://example.com/a".into(),
                folders: Vec::new(),
            }],
            visits: Vec::new(),
        };
        write(&conn, &ws, &http, 0, now, 180).unwrap();
        let https = Collected {
            profiles: 1,
            denied: false,
            warnings: Vec::new(),
            bookmarks: vec![Bookmark {
                name: "Example".into(),
                url: "https://example.com/a".into(),
                folders: Vec::new(),
            }],
            visits: Vec::new(),
        };
        let report = write(&conn, &ws, &https, 0, now, 180).unwrap();
        assert_eq!(report.bookmarks, 0);
        assert_eq!(report.upgraded_bookmarks, 1);

        let urls: Vec<String> = conn
            .prepare("SELECT url FROM nodes WHERE workspace_id = ?1 AND retained = 1")
            .unwrap()
            .query_map(params![ws], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(urls, vec!["https://example.com/a".to_string()]);

        // 已有的 https 不会被再次导入的 http 降级。
        write(&conn, &ws, &http, 0, now, 180).unwrap();
        let url: String = conn
            .query_row(
                "SELECT url FROM nodes WHERE workspace_id = ?1 AND retained = 1",
                params![ws],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(url, "https://example.com/a");
    }

    #[test]
    fn bookmarks_become_retained_bookmark_nodes_and_skip_duplicates() {
        let conn = mem();
        let ws = workspace(&conn);
        let now = db::now_ms();
        let collected = Collected {
            profiles: 1,
            denied: false,
            warnings: Vec::new(),
            bookmarks: vec![
                Bookmark {
                    name: "Rust".into(),
                    url: "https://www.rust-lang.org/".into(),
                    folders: Vec::new(),
                },
                Bookmark {
                    name: "".into(),
                    url: "https://example.com/a".into(),
                    folders: vec!["技术".into(), "前端".into()],
                },
            ],
            visits: Vec::new(),
        };
        let report = write(&conn, &ws, &collected, 0, now, 180).unwrap();
        assert_eq!(report.bookmarks, 2);
        assert_eq!(report.skipped_bookmarks, 0);

        let (state, retained, title): (String, i64, String) = conn
            .query_row(
                "SELECT state, retained, title FROM nodes WHERE url = 'https://www.rust-lang.org/'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, "archived");
        assert_eq!(retained, 1);
        assert_eq!(title, "Rust");
        let archive_kind: String = conn
            .query_row(
                "SELECT g.kind FROM nodes n JOIN groups g ON g.id = n.group_id WHERE n.url = ?1",
                params!["https://www.rust-lang.org/"],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(archive_kind, "bookmarks");
        // 无标题书签用域名兜底。
        let domain_title: String = conn
            .query_row(
                "SELECT title FROM nodes WHERE url = 'https://example.com/a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(domain_title, "example.com");

        // 目录链：技术 → 前端 → 书签，目录节点不占用收藏标记。
        let (tech_id, tech_kind): (String, String) = conn
            .query_row(
                "SELECT id, kind FROM nodes WHERE title = '技术' AND kind = 'folder'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(tech_kind, "folder");
        let (front_parent, front_kind): (Option<String>, String) = conn
            .query_row(
                "SELECT parent_id, kind FROM nodes WHERE title = '前端'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(front_parent.as_deref(), Some(tech_id.as_str()));
        assert_eq!(front_kind, "folder");
        let (leaf_parent, leaf_collapsed): (String, i64) = conn
            .query_row(
                "SELECT parent_id, collapsed FROM nodes WHERE url = 'https://example.com/a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let front_id: String = conn
            .query_row("SELECT id FROM nodes WHERE title = '前端'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(leaf_parent, front_id);
        assert_eq!(leaf_collapsed, 0);

        // 第二次导入同一批书签全部跳过，目录也不会重复创建。
        let again = write(&conn, &ws, &collected, 0, now, 180).unwrap();
        assert_eq!(again.bookmarks, 0);
        assert_eq!(again.skipped_bookmarks, 2);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 4);
    }

    #[test]
    fn chrome_history_join_reads_urls_table() {
        let dir = std::env::temp_dir().join(format!(
            "pinea-history-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("History");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT,
                     hidden INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE visits (url INTEGER, visit_time INTEGER,
                     visit_duration INTEGER NOT NULL DEFAULT 0);",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO urls (id, url, title, hidden) VALUES
                 (7, 'https://react.dev/', 'React', 0),
                 (8, 'https://hidden.example/', 'Hidden', 1)",
                [],
            )
            .unwrap();
            let micros = (crate::db::now_ms() + CHROME_EPOCH_OFFSET_MS) * 1000;
            conn.execute(
                "INSERT INTO visits (url, visit_time) VALUES
                 (7, ?1), (7, ?2), (8, ?1)",
                params![micros, micros - 60_000_000],
            )
            .unwrap();
        }
        // visits.url 是 urls.id 的外键，不能直接当 URL 读；隐藏页面要过滤。
        let out = read_visits_copy(&path, crate::db::now_ms() - 180 * 86_400_000).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].url, "https://react.dev/");
        assert_eq!(out[0].title, "React");
        assert!(out[0].visited_at > 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn history_import_keeps_visit_times_and_dedupes() {
        let conn = mem();
        let ws = workspace(&conn);
        let now = db::now_ms();
        let visits = vec![
            Visit {
                url: "https://a.example.com/x".into(),
                title: "A".into(),
                visited_at: now - 60_000,
            },
            // 同一 (url, visited_at) 重复出现只落一条。
            Visit {
                url: "https://a.example.com/x".into(),
                title: "A".into(),
                visited_at: now - 60_000,
            },
            // 仅尾部斜杠不同、访问时刻相同的记录按 norm_url 去重。
            Visit {
                url: "https://a.example.com/x/".into(),
                title: "A".into(),
                visited_at: now - 60_000,
            },
            Visit {
                url: "https://b.example.com/y".into(),
                title: "B".into(),
                visited_at: now - 120_000,
            },
        ];
        let collected = Collected {
            profiles: 1,
            denied: false,
            warnings: Vec::new(),
            bookmarks: Vec::new(),
            visits,
        };
        let report = write(&conn, &ws, &collected, 0, now, 180).unwrap();
        assert_eq!(report.history, 2);
        assert_eq!(report.skipped_history, 2);

        // 30 分钟内的两次访问不会被合并。
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM history WHERE url = 'https://a.example.com/x'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
        let (norm, domain): (String, String) = conn
            .query_row(
                "SELECT norm_url, domain FROM history WHERE url = 'https://b.example.com/y'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(norm, "https://b.example.com/y");
        assert_eq!(domain, "b.example.com");

        // 再次导入同样全部跳过。
        let again = write(&conn, &ws, &collected, 0, now, 180).unwrap();
        assert_eq!(again.history, 0);
        assert_eq!(again.skipped_history, 4);
    }

    #[test]
    fn history_import_applies_the_retention_cutoff() {
        let conn = mem();
        let ws = workspace(&conn);
        let now = db::now_ms();
        let cutoff = now - 30 * 86_400_000;
        let collected = Collected {
            profiles: 1,
            denied: false,
            warnings: Vec::new(),
            bookmarks: Vec::new(),
            visits: vec![
                Visit {
                    url: "https://old.example.com/".into(),
                    title: "Old".into(),
                    visited_at: cutoff - 1,
                },
                Visit {
                    url: "https://new.example.com/".into(),
                    title: "New".into(),
                    visited_at: now - 1000,
                },
            ],
        };
        let report = write(&conn, &ws, &collected, cutoff, now, 180).unwrap();
        assert_eq!(report.history, 1);
        assert_eq!(report.skipped_history, 1);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }
}
