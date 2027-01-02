use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn new_id(prefix: &str) -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    format!("{}_{}", prefix, &raw[..10])
}

#[derive(Serialize, Clone, Debug)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub color: String,
    pub isolated: bool,
    pub sort: i64,
    /// True only for the synthetic incognito workspace (never persisted).
    pub incognito: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct GroupView {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub kind: String,
    pub collapsed: bool,
    pub nodes: Vec<NodeView>,
}

#[derive(Serialize, Clone, Debug)]
pub struct NodeView {
    pub id: String,
    pub workspace_id: String,
    pub group_id: String,
    pub parent_id: Option<String>,
    /// "tab" (default) or "folder". Folder nodes only exist in the archive
    /// group today: they carry the Chrome bookmark hierarchy and never load.
    pub kind: String,
    pub collapsed: bool,
    pub url: String,
    pub title: String,
    pub domain: String,
    pub favicon: String,
    pub state: String,
    pub pinned: bool,
    pub retained: bool,
    pub zoom: f64,
    pub created_at: i64,
    pub accessed_at: i64,
    pub archived_at: Option<i64>,
    pub visit_count: i64,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub path: String,
    /// True for runtime-only incognito tabs (no row in `nodes`).
    pub incognito: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct SettingsView {
    pub loaded_cap: u32,
    pub warm_min: u32,
    pub cold_min: u32,
    pub cache_quota_mb: u32,
    pub whitelist: Vec<String>,
    pub search_engine: String,
    pub sidebar_collapsed: bool,
    /// History retention in days; 0 keeps everything until the row cap.
    pub history_days: u32,
    /// Global font-size tier: "small" | "standard" | "large" | "larger".
    /// Drives the shell UI webview zoom and every page webview's base scale.
    pub font_size: String,
    /// Built-in ad/tracker blocking (stage 1 script guard). Default on.
    pub adblock_enabled: bool,
    /// Hosts exempt from ad blocking (exact host or subdomain match).
    pub adblock_allowlist: Vec<String>,
    /// Custom download directory (absolute path). Empty means the platform
    /// default (`<Downloads>/Pinea`). Device-local: never synced, because
    /// the path rarely exists on another machine. In snapshots sent to the
    /// UI this is replaced with the effective directory (see
    /// `browser::build_snapshot`); `download_dir_custom` says whether the
    /// user picked it.
    pub download_dir: String,
    pub download_dir_custom: bool,
    /// Ask where to save before every download (native save dialog).
    /// Cancelling the dialog cancels the download.
    pub download_ask: bool,
}

/// Font-size tiers. "standard" is the default and maps to 16px body text
/// (matching the browser default); the others are 14/18/20px.
pub const FONT_SIZE_SMALL: &str = "small";
pub const FONT_SIZE_STANDARD: &str = "standard";
pub const FONT_SIZE_LARGE: &str = "large";
pub const FONT_SIZE_LARGER: &str = "larger";

/// Both the shell stylesheet and page webviews use a 16px body font at zoom
/// 1.0, so shell zoom and page scale share one base. Scaling the whole shell
/// webview (not only font-size declarations) keeps padding, gaps and row
/// heights in proportion to the text instead of leaving larger glyphs cramped.
pub const BASE_FONT_PX: f64 = 16.0;

pub fn normalize_font_size(value: &str) -> String {
    match value {
        FONT_SIZE_SMALL | FONT_SIZE_LARGE | FONT_SIZE_LARGER => value.to_string(),
        _ => FONT_SIZE_STANDARD.to_string(),
    }
}

/// Target base font size in CSS px for a tier (14 / 16 / 18 / 20).
pub fn font_px_of(tier: &str) -> f64 {
    match tier {
        FONT_SIZE_SMALL => 14.0,
        FONT_SIZE_LARGE => 18.0,
        FONT_SIZE_LARGER => 20.0,
        _ => 16.0,
    }
}

/// Shell webview zoom for a tier so its 16px body renders at target px.
pub fn shell_zoom_of(tier: &str) -> f64 {
    font_px_of(tier) / BASE_FONT_PX
}

/// Multiplier applied on top of each page's own zoom so page body text
/// renders at target px (pages default to 16px at zoom 1.0).
pub fn page_scale_of(tier: &str) -> f64 {
    font_px_of(tier) / BASE_FONT_PX
}

#[derive(Serialize, Clone, Debug)]
pub struct DownloadView {
    pub id: i64,
    pub url: String,
    pub filename: String,
    pub path: String,
    pub state: String,
    pub created_at: i64,
    /// "", "caution" or "high" — advisory only, downloads are never blocked.
    pub risk: String,
    pub risk_reason: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct MemStats {
    pub total_mb: f64,
    pub self_mb: f64,
    pub engine_mb: f64,
    pub app_mb: f64,
    pub tab_mb: f64,
    pub child_count: usize,
    pub app_proc_count: usize,
    pub tab_proc_count: usize,
    pub cpu_percent: f64,
}

#[derive(Serialize, Clone, Debug)]
pub struct LoadedTabView {
    pub id: String,
    pub title: String,
    pub domain: String,
    pub state: String,
    pub idle_secs: i64,
    pub root: bool,
    pub root_reason: Option<String>,
    pub is_active: bool,
    /// 悬停预加载、从未显示过的隐藏 webview（计入 loaded 与预载，不算活跃）。
    pub preloaded: bool,
    pub incognito: bool,
}

/// 单个标签组的内存估算。引擎不提供按标签精确记账，这里把标签渲染进程
/// 总占用按已加载标签数均摊后再按组求和，只能用于相对比较（见 design.md 4.3）。
#[derive(Serialize, Clone, Debug, Default)]
pub struct GroupMemView {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// 组内标签节点数（不含目录节点与已归档节点）。
    pub tabs: usize,
    /// 组内已加载（活跃 + 温存）标签数。
    pub loaded: usize,
    pub est_mb: f64,
    /// 无痕标签的合成分组：普通工作区里只暴露数量与估算值。
    pub incognito: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct BudgetView {
    pub total_mb: f64,
    pub self_mb: f64,
    pub engine_mb: f64,
    pub app_mb: f64,
    pub tab_mb: f64,
    pub child_count: usize,
    pub app_proc_count: usize,
    pub tab_proc_count: usize,
    pub cpu_percent: f64,
    pub memory_budget_mb: f64,
    /// 已加载标签总数：当前活跃 + 后台隐藏 + 预载 + 温存。
    pub loaded: usize,
    /// 已加载且用户实际打开过的标签数（前台 + 后台，与侧栏运行中圆点同口径）。
    pub live: usize,
    /// 悬停预加载、从未显示过的隐藏 webview 数。
    pub preloaded: usize,
    pub warm: usize,
    /// 本会话内被冷存的标签数（不含本次会话从未打开的节点）。
    pub cold: usize,
    pub archived: usize,
    pub cap: u32,
    pub warm_min: u32,
    pub cold_min: u32,
    /// Whether this build can actually freeze a warm tab (WebView2 only).
    pub warm_supported: bool,
    /// Grace window (minutes) after a cold/archived tab is restored, during
    /// which the GC will not reap it again.
    pub restore_grace_min: u32,
    pub cache_quota_mb: u32,
    /// Measured WebView data-directory usage (MB). Includes cookies,
    /// localStorage and IndexedDB, not just the HTTP cache.
    pub cache_mb: f64,
    /// Whether the build can clear the HTTP cache itself (Windows/macOS).
    pub cache_supported: bool,
    /// Last HTTP-cache clear triggered by the quota (0 = never).
    pub cache_cleared_at: i64,
    /// Last time the data directory was measured (0 = not yet).
    pub cache_checked_at: i64,
    pub reclaim_lag: bool,
    pub loaded_tabs: Vec<LoadedTabView>,
    /// 本会话被冷存的标签（对应 `cold` 计数），用于面板展示「谁被冷存了」。
    pub cold_tabs: Vec<LoadedTabView>,
    pub group_mem: Vec<GroupMemView>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Counts {
    pub live: usize,
    pub warm: usize,
    pub cold: usize,
    pub archived: usize,
}

#[derive(Serialize, Clone, Debug)]
pub struct Snapshot {
    pub workspaces: Vec<Workspace>,
    pub active_workspace: String,
    pub groups: Vec<GroupView>,
    pub pinned: Vec<NodeView>,
    pub active_tab: Option<String>,
    pub settings: SettingsView,
    pub budget: BudgetView,
    pub downloads: Vec<DownloadView>,
    pub closed_tabs: Vec<ClosedTabView>,
    pub platform: String,
    /// 当前应用版本（Cargo.toml 的 [package] version，构建前由
    /// scripts/sync-version.mjs 从 package.json 同步）。
    pub version: String,
    /// 本机系统 WebView 引擎版本（关于页展示，见 `engine::info`）。
    pub engine: String,
    pub counts: Counts,
    /// An incognito session exists (its workspace may not be the active one).
    pub incognito_active: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct ClosedTabView {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub domain: String,
    pub closed_at: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct HistoryView {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub domain: String,
    pub visited_at: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct HistoryPage {
    pub items: Vec<HistoryView>,
    pub total: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct SearchTab {
    pub id: String,
    pub title: String,
    pub url: String,
    pub domain: String,
    pub state: String,
    pub path: String,
    pub accessed_at: i64,
    pub pinned: bool,
    pub retained: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct SearchHistory {
    pub url: String,
    pub title: String,
    pub visited_at: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct SearchResults {
    pub tabs: Vec<SearchTab>,
    pub history: Vec<SearchHistory>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct NodeRow {
    pub id: String,
    pub workspace_id: String,
    pub group_id: String,
    pub parent_id: Option<String>,
    pub kind: String,
    pub collapsed: bool,
    pub url: String,
    pub norm_url: String,
    pub title: String,
    pub state: String,
    pub pinned: bool,
    pub retained: bool,
    pub zoom: f64,
    pub profile: String,
    pub url_seq: Vec<String>,
    pub url_idx: usize,
    pub created_at: i64,
    pub accessed_at: i64,
    pub archived_at: Option<i64>,
    pub scroll_y: i64,
    pub visit_count: i64,
}

impl NodeRow {
    pub fn from_row(r: &Row<'_>) -> rusqlite::Result<Self> {
        let seq_raw: String = r.get("url_seq")?;
        let url_seq: Vec<String> = serde_json::from_str(&seq_raw).unwrap_or_default();
        Ok(NodeRow {
            id: r.get("id")?,
            workspace_id: r.get("workspace_id")?,
            group_id: r.get("group_id")?,
            parent_id: r.get("parent_id")?,
            kind: r.get("kind")?,
            collapsed: r.get::<_, i64>("collapsed")? != 0,
            url: r.get("url")?,
            norm_url: r.get("norm_url")?,
            title: r.get("title")?,
            state: r.get("state")?,
            pinned: r.get::<_, i64>("pinned")? != 0,
            retained: r.get::<_, i64>("retained")? != 0,
            zoom: r.get("zoom")?,
            profile: r.get("profile")?,
            url_seq,
            url_idx: r.get::<_, i64>("url_idx")? as usize,
            created_at: r.get("created_at")?,
            accessed_at: r.get("accessed_at")?,
            archived_at: r.get("archived_at")?,
            scroll_y: r.get("scroll_y")?,
            visit_count: r.get("visit_count")?,
        })
    }
}

pub fn open(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
        .map_err(|e| e.to_string())?;
    init_schema(&conn)?;
    // 上次会话遗留的暂停中/已暂停记录随进程退出失去引擎句柄，无法继续。
    let _ = conn.execute(
        "UPDATE downloads SET state = 'canceled' WHERE state IN ('pausing', 'paused', 'resuming')",
        [],
    );
    Ok(conn)
}

pub(crate) fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS workspaces (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            color TEXT NOT NULL DEFAULT 'pine',
            isolated INTEGER NOT NULL DEFAULT 0,
            sort INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS groups (
            id TEXT PRIMARY KEY,
            workspace_id TEXT NOT NULL,
            name TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'custom',
            sort INTEGER NOT NULL DEFAULT 0,
            collapsed INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS nodes (
            id TEXT PRIMARY KEY,
            workspace_id TEXT NOT NULL,
            group_id TEXT NOT NULL,
            parent_id TEXT,
            kind TEXT NOT NULL DEFAULT 'tab',
            collapsed INTEGER NOT NULL DEFAULT 0,
            url TEXT NOT NULL,
            norm_url TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            state TEXT NOT NULL DEFAULT 'cold',
            pinned INTEGER NOT NULL DEFAULT 0,
            retained INTEGER NOT NULL DEFAULT 0,
            zoom REAL NOT NULL DEFAULT 1.0,
            profile TEXT NOT NULL DEFAULT 'default',
            url_seq TEXT NOT NULL DEFAULT '[]',
            url_idx INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL,
            accessed_at INTEGER NOT NULL,
            archived_at INTEGER,
            scroll_y INTEGER NOT NULL DEFAULT 0,
            visit_count INTEGER NOT NULL DEFAULT 1
        );
        CREATE INDEX IF NOT EXISTS idx_nodes_ws ON nodes(workspace_id);
        CREATE INDEX IF NOT EXISTS idx_nodes_dedupe ON nodes(workspace_id, profile, norm_url);
        CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            url TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            visited_at INTEGER NOT NULL,
            norm_url TEXT NOT NULL DEFAULT '',
            domain TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_history_time ON history(visited_at);
        CREATE INDEX IF NOT EXISTS idx_history_url ON history(url, visited_at);
        CREATE TABLE IF NOT EXISTS closed_tabs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            url TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            workspace_id TEXT NOT NULL,
            group_id TEXT,
            zoom REAL NOT NULL DEFAULT 1.0,
            closed_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_closed_time ON closed_tabs(closed_at);
        CREATE TABLE IF NOT EXISTS downloads (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            url TEXT NOT NULL,
            filename TEXT NOT NULL,
            path TEXT NOT NULL,
            state TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS site_permissions (
            origin TEXT NOT NULL,
            kind TEXT NOT NULL,
            decision TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (origin, kind)
        );
        CREATE TABLE IF NOT EXISTS ai_usage (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts INTEGER NOT NULL,
            model TEXT NOT NULL DEFAULT '',
            prompt_tokens INTEGER NOT NULL DEFAULT 0,
            completion_tokens INTEGER NOT NULL DEFAULT 0,
            billing TEXT NOT NULL DEFAULT 'byok',
            feature TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_ai_usage_ts ON ai_usage(ts);
        CREATE TABLE IF NOT EXISTS ai_agent_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts INTEGER NOT NULL,
            task_id TEXT NOT NULL,
            step INTEGER NOT NULL DEFAULT 0,
            url TEXT NOT NULL DEFAULT '',
            action TEXT NOT NULL DEFAULT '',
            target TEXT NOT NULL DEFAULT '',
            detail TEXT NOT NULL DEFAULT '',
            permission TEXT NOT NULL DEFAULT 'auto',
            outcome TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_ai_agent_log_task ON ai_agent_log(task_id, step);
        CREATE TABLE IF NOT EXISTS ai_agent_task (
            task_id TEXT PRIMARY KEY,
            goal TEXT NOT NULL,
            tab_id TEXT NOT NULL DEFAULT '',
            state TEXT NOT NULL DEFAULT 'running',
            step INTEGER NOT NULL DEFAULT 0,
            summary TEXT NOT NULL DEFAULT '',
            error TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            finished_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_ai_agent_task_created ON ai_agent_task(created_at DESC);
        "#,
    )
    .map_err(|e| e.to_string())?;

    // 进程退出后内存会话无法续跑：把上次残留的运行态标记为已中断，避免历史里误显示为运行中。
    let _ = conn.execute(
        "UPDATE ai_agent_task SET state = 'interrupted', finished_at = updated_at WHERE state = 'running'",
        [],
    );

    // Migration: the history browser needs derived columns for grouping. These
    // ALTERs fail harmlessly on databases created with the columns above.
    let _ = conn.execute(
        "ALTER TABLE history ADD COLUMN norm_url TEXT NOT NULL DEFAULT ''",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE history ADD COLUMN domain TEXT NOT NULL DEFAULT ''",
        [],
    );
    // Chrome 导入按 (norm_url, visited_at) 去重，补一个与去重键对齐的索引。
    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_history_norm ON history(norm_url, visited_at)",
        [],
    );
    // Migration: 归档组内的书签目录节点（kind='folder'，可折叠）。
    let _ = conn.execute(
        "ALTER TABLE nodes ADD COLUMN kind TEXT NOT NULL DEFAULT 'tab'",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE nodes ADD COLUMN collapsed INTEGER NOT NULL DEFAULT 0",
        [],
    );

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM workspaces", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if count == 0 {
        let ws = new_id("w");
        conn.execute(
            "INSERT INTO workspaces (id, name, color, isolated, sort, created_at) VALUES (?1, ?2, ?3, 0, 0, ?4)",
            params![ws, "默认工作区", "pine", now_ms()],
        )
        .map_err(|e| e.to_string())?;
        create_builtin_groups(conn, &ws)?;
    }
    // Migration: the built-in inbox group was renamed 「收件箱」→「未分组」→「浏览中」→「默认分组」.
    let _ = conn.execute(
        "UPDATE groups SET name = '默认分组' WHERE kind = 'inbox' AND name IN ('收件箱', '未分组', '浏览中')",
        [],
    );
    // Migration: 新增内置「收藏」分组，并把已归档分组里的收藏节点（retained=1）
    // 迁过去；导入的书签目录节点也会随之搬移。
    let workspaces: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT id FROM workspaces")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    for ws in workspaces {
        ensure_bookmarks_group(conn, &ws)?;
    }
    Ok(())
}

/// 确保工作区存在「收藏」分组，并把误落在已归档分组里的收藏迁回。
/// 幂等：每次启动都可执行；只搬 `retained=1` 的归档节点。
pub fn ensure_bookmarks_group(conn: &Connection, workspace_id: &str) -> Result<(), String> {
    let exists: bool = conn
        .query_row(
            "SELECT 1 FROM groups WHERE workspace_id = ?1 AND kind = 'bookmarks' LIMIT 1",
            params![workspace_id],
            |_| Ok(()),
        )
        .optional()
        .ok()
        .flatten()
        .is_some();
    if !exists {
        conn.execute(
            "INSERT INTO groups (id, workspace_id, name, kind, sort, collapsed, created_at) VALUES (?1, ?2, '收藏', 'bookmarks', 500, 1, ?3)",
            params![new_id("g"), workspace_id, now_ms()],
        )
        .map_err(|e| e.to_string())?;
    }
    let Some(bookmarks) = bookmarks_group_id(conn, workspace_id) else {
        return Ok(());
    };
    if let Some(archive) = archive_group_id(conn, workspace_id) {
        conn.execute(
            "UPDATE nodes SET group_id = ?1
             WHERE workspace_id = ?2 AND group_id = ?3 AND state = 'archived'
               AND (retained = 1 OR kind = 'folder')",
            params![bookmarks, workspace_id, archive],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn create_builtin_groups(conn: &Connection, workspace_id: &str) -> Result<(), String> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO groups (id, workspace_id, name, kind, sort, collapsed, created_at) VALUES (?1, ?2, '默认分组', 'inbox', 0, 0, ?3)",
        params![new_id("g"), workspace_id, now],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO groups (id, workspace_id, name, kind, sort, collapsed, created_at) VALUES (?1, ?2, '收藏', 'bookmarks', 500, 1, ?3)",
        params![new_id("g"), workspace_id, now],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO groups (id, workspace_id, name, kind, sort, collapsed, created_at) VALUES (?1, ?2, '已归档', 'archive', 999, 1, ?3)",
        params![new_id("g"), workspace_id, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_settings(conn: &Connection) -> SettingsView {
    let num = |k: &str, d: u32| -> u32 {
        get_setting(conn, k)
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(d)
    };
    let whitelist = get_setting(conn, "whitelist")
        .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
        .unwrap_or_default();
    SettingsView {
        loaded_cap: num("loaded_cap", 7).clamp(2, 24),
        warm_min: num("warm_min", 3).clamp(1, 120),
        cold_min: num("cold_min", 15).clamp(2, 480),
        cache_quota_mb: num("cache_quota_mb", 1024).clamp(128, 16384),
        whitelist,
        search_engine: get_setting(conn, "search_engine").unwrap_or_else(|| "bing".into()),
        sidebar_collapsed: get_setting(conn, "sidebar_collapsed")
            .map(|v| v == "1")
            .unwrap_or(false),
        history_days: get_setting(conn, "history_days")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(180)
            .min(3650),
        font_size: normalize_font_size(
            &get_setting(conn, "font_size").unwrap_or_else(|| FONT_SIZE_STANDARD.into()),
        ),
        adblock_enabled: get_setting(conn, "adblock_enabled")
            .map(|v| v != "0")
            .unwrap_or(true),
        adblock_allowlist: get_setting(conn, "adblock_allowlist")
            .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
            .unwrap_or_default(),
        download_dir: get_setting(conn, "download_dir")
            .map(|v| v.trim().to_string())
            .filter(|v| std::path::Path::new(v).is_absolute())
            .unwrap_or_default(),
        download_dir_custom: get_setting(conn, "download_dir")
            .map(|v| std::path::Path::new(v.trim()).is_absolute())
            .unwrap_or(false),
        download_ask: get_setting(conn, "download_ask")
            .map(|v| v == "1")
            .unwrap_or(false),
    }
}

pub fn inbox_group_id(conn: &Connection, workspace_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT id FROM groups WHERE workspace_id = ?1 AND kind = 'inbox' LIMIT 1",
        params![workspace_id],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn archive_group_id(conn: &Connection, workspace_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT id FROM groups WHERE workspace_id = ?1 AND kind = 'archive' LIMIT 1",
        params![workspace_id],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

/// 内置「收藏」分组：Ctrl+D 收藏与一次性导入的书签都落在这里。
pub fn bookmarks_group_id(conn: &Connection, workspace_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT id FROM groups WHERE workspace_id = ?1 AND kind = 'bookmarks' LIMIT 1",
        params![workspace_id],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn get_node(conn: &Connection, id: &str) -> Option<NodeRow> {
    conn.query_row("SELECT * FROM nodes WHERE id = ?1", params![id], NodeRow::from_row)
        .optional()
        .ok()
        .flatten()
}

pub fn domain_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default()
}

pub fn favicon_of(url: &str) -> String {
    let d = domain_of(url);
    if d.is_empty() {
        String::new()
    } else {
        format!("https://{}/favicon.ico", d)
    }
}

pub fn normalize_url(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(mut u) => {
            u.set_fragment(None);
            let s = u.as_str().trim_end_matches('/').to_string();
            s
        }
        Err(_) => raw.trim().to_string(),
    }
}

/// Visits to the same URL inside this window collapse into one row, so reloads,
/// redirect chains and close-time backfills do not spam the history list.
const HISTORY_MERGE_WINDOW_MS: i64 = 30 * 60 * 1000;
/// Hard row cap; bounds the table even when retention is set to "forever".
const HISTORY_MAX_ROWS: i64 = 200_000;

/// Record one main-frame visit and return the row id, so the caller can
/// backfill the title once the document reports it.
pub fn record_history(conn: &Connection, url: &str, title: &str, now: i64) -> Option<i64> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    let norm = normalize_url(url);
    let domain = domain_of(url);
    let recent: Option<i64> = conn
        .query_row(
            "SELECT id FROM history WHERE url = ?1 AND visited_at >= ?2 ORDER BY visited_at DESC LIMIT 1",
            params![url, now - HISTORY_MERGE_WINDOW_MS],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if let Some(hid) = recent {
        let _ = conn.execute(
            "UPDATE history SET visited_at = ?1, title = CASE WHEN ?2 <> '' THEN ?2 ELSE title END, norm_url = ?3, domain = ?4 WHERE id = ?5",
            params![now, title, norm, domain, hid],
        );
        Some(hid)
    } else {
        conn.execute(
            "INSERT INTO history (url, title, visited_at, norm_url, domain) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![url, title, now, norm, domain],
        )
        .ok()?;
        Some(conn.last_insert_rowid())
    }
}

/// Drop visits older than the retention window (0 = keep everything), then
/// enforce the hard row cap.
pub fn prune_history(conn: &Connection, days: u32) {
    if days > 0 {
        let cutoff = now_ms() - days as i64 * 86_400_000;
        let _ = conn.execute(
            "DELETE FROM history WHERE visited_at < ?1",
            params![cutoff],
        );
    }
    let _ = conn.execute(
        "DELETE FROM history WHERE id NOT IN (SELECT id FROM history ORDER BY visited_at DESC LIMIT ?1)",
        params![HISTORY_MAX_ROWS],
    );
}

/// Manual history clear. `since_ms = None` deletes everything; otherwise only
/// visits at or after the cutoff. Returns the number of deleted rows.
pub fn clear_history_since(conn: &Connection, since_ms: Option<i64>) -> Result<usize, String> {
    let n = match since_ms {
        Some(since) => conn.execute("DELETE FROM history WHERE visited_at >= ?1", params![since]),
        None => conn.execute("DELETE FROM history", []),
    }
    .map_err(|e| e.to_string())?;
    Ok(n)
}

/// Manual Agent task-history clear (tasks + their step logs). Running tasks are
/// preserved so the in-process agent loop never loses its task row.
pub fn clear_agent_history(conn: &mut Connection, since_ms: Option<i64>) -> Result<usize, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let ids: Vec<String> = match since_ms {
        Some(since) => {
            let mut stmt = tx
                .prepare(
                    "SELECT task_id FROM ai_agent_task WHERE created_at >= ?1 AND state != 'running'",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![since], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            rows
        }
        None => {
            let mut stmt = tx
                .prepare("SELECT task_id FROM ai_agent_task WHERE state != 'running'")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            rows
        }
    };
    for id in &ids {
        tx.execute("DELETE FROM ai_agent_log WHERE task_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM ai_agent_task WHERE task_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        conn
    }

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn history_merges_recent_visits() {
        let conn = mem();
        let now = 1_700_000_000_000i64;
        let a = record_history(&conn, "https://example.com/a", "", now).unwrap();
        let b = record_history(&conn, "https://example.com/a", "标题", now + 60_000).unwrap();
        assert_eq!(a, b);
        assert_eq!(count(&conn), 1);
        let title: String = conn
            .query_row("SELECT title FROM history WHERE id = ?1", params![a], |r| r.get(0))
            .unwrap();
        assert_eq!(title, "标题");
        let domain: String = conn
            .query_row("SELECT domain FROM history WHERE id = ?1", params![a], |r| r.get(0))
            .unwrap();
        assert_eq!(domain, "example.com");
    }

    #[test]
    fn history_opens_a_new_row_outside_the_merge_window() {
        let conn = mem();
        let now = 1_700_000_000_000i64;
        let a = record_history(&conn, "https://example.com/a", "", now).unwrap();
        let c = record_history(&conn, "https://example.com/a", "", now + 32 * 60_000).unwrap();
        assert_ne!(a, c);
        assert_eq!(count(&conn), 2);
    }

    #[test]
    fn history_ignores_non_web_urls() {
        let conn = mem();
        assert!(record_history(&conn, "about:blank", "", now_ms()).is_none());
        assert!(record_history(&conn, "file:///tmp/a.html", "", now_ms()).is_none());
        assert_eq!(count(&conn), 0);
    }

    #[test]
    fn prune_history_applies_retention_window() {
        let conn = mem();
        let now = now_ms();
        record_history(&conn, "https://old.example.com/", "", now - 400 * 86_400_000);
        record_history(&conn, "https://new.example.com/", "", now);
        assert_eq!(count(&conn), 2);
        prune_history(&conn, 180);
        let urls: Vec<String> = {
            let mut stmt = conn.prepare("SELECT url FROM history").unwrap();
            let rows = stmt.query_map([], |r| r.get(0)).unwrap();
            rows.filter_map(|r| r.ok()).collect()
        };
        assert_eq!(urls, vec!["https://new.example.com/".to_string()]);
        // 0 means "keep everything until the row cap".
        prune_history(&conn, 0);
        assert_eq!(count(&conn), 1);
    }

    #[test]
    fn clear_history_since_respects_cutoff() {
        let conn = mem();
        let now = 1_700_000_000_000i64;
        record_history(&conn, "https://old.example.com/", "", now - 10_000).unwrap();
        record_history(&conn, "https://new.example.com/", "", now).unwrap();
        assert_eq!(clear_history_since(&conn, Some(now - 5_000)).unwrap(), 1);
        assert_eq!(count(&conn), 1);
        assert_eq!(clear_history_since(&conn, None).unwrap(), 1);
        assert_eq!(count(&conn), 0);
    }

    #[test]
    fn clear_agent_history_removes_logs_and_keeps_running() {
        let mut conn = mem();
        let now = 1_700_000_000_000i64;
        for (id, state, created) in [
            ("t-old", "done", now - 10_000),
            ("t-new", "done", now),
            ("t-running", "running", now),
        ] {
            conn.execute(
                "INSERT INTO ai_agent_task (task_id, goal, tab_id, state, step, summary, error, created_at, updated_at) \
                 VALUES (?1, 'goal', 'n1', ?2, 1, '', '', ?3, ?3)",
                rusqlite::params![id, state, created],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO ai_agent_log (ts, task_id, step, action, detail) VALUES (?1, ?2, 1, 'extract', 'detail')",
                rusqlite::params![created, id],
            )
            .unwrap();
        }
        let task_count = |c: &Connection| -> i64 {
            c.query_row("SELECT COUNT(*) FROM ai_agent_task", [], |r| r.get(0))
                .unwrap()
        };
        let log_count = |c: &Connection| -> i64 {
            c.query_row("SELECT COUNT(*) FROM ai_agent_log", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(clear_agent_history(&mut conn, Some(now - 5_000)).unwrap(), 1);
        assert_eq!(task_count(&conn), 2);
        assert_eq!(log_count(&conn), 2);
        assert_eq!(clear_agent_history(&mut conn, None).unwrap(), 1);
        assert_eq!(task_count(&conn), 1);
        assert_eq!(log_count(&conn), 1);
    }

    #[test]
    fn resolve_input_handles_urls_hosts_and_search() {
        assert_eq!(
            resolve_input("  https://example.com/a?b=1  ", "bing").as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(resolve_input("about:blank", "bing").as_deref(), Some("about:blank"));
        assert_eq!(resolve_input("example.com", "bing").as_deref(), Some("https://example.com"));
        assert_eq!(
            resolve_input("example.com/path", "bing").as_deref(),
            Some("https://example.com/path")
        );
        assert_eq!(
            resolve_input("localhost:3000", "bing").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            resolve_input("127.0.0.1:8080/x", "bing").as_deref(),
            Some("http://127.0.0.1:8080/x")
        );
        assert_eq!(resolve_input("10.0.0.8", "bing").as_deref(), Some("https://10.0.0.8"));
        assert_eq!(
            resolve_input("rust", "bing").as_deref(),
            Some("https://www.bing.com/search?q=rust")
        );
        assert_eq!(
            resolve_input("rust", "google").as_deref(),
            Some("https://www.google.com/search?q=rust")
        );
        assert_eq!(
            resolve_input("rust", "duckduckgo").as_deref(),
            Some("https://duckduckgo.com/?q=rust")
        );
        assert_eq!(
            resolve_input("rust", "baidu").as_deref(),
            Some("https://www.baidu.com/s?wd=rust")
        );
        assert_eq!(
            resolve_input("rust", "unknown").as_deref(),
            Some("https://www.bing.com/search?q=rust")
        );
        assert_eq!(
            resolve_input("hello world", "bing").as_deref(),
            Some("https://www.bing.com/search?q=hello+world")
        );
        assert_eq!(resolve_input("   ", "bing"), None);
        assert_eq!(resolve_input("", "bing"), None);
    }

    #[test]
    fn normalize_url_and_host_helpers() {
        assert_eq!(
            normalize_url("https://example.com/"),
            normalize_url("https://example.com")
        );
        assert_eq!(normalize_url("https://example.com/a/#frag"), "https://example.com/a");
        assert_eq!(normalize_url("  not a url  "), "not a url");
        assert_eq!(
            domain_of("https://sub.example.com:8443/path?q=1#f"),
            "sub.example.com"
        );
        assert_eq!(domain_of("about:blank"), "");
        assert_eq!(
            favicon_of("https://example.com/x"),
            "https://example.com/favicon.ico"
        );
        assert_eq!(favicon_of("not a url"), "");
    }

    #[test]
    fn font_tier_helpers_match_ui_tiers() {
        assert_eq!(normalize_font_size("small"), "small");
        assert_eq!(normalize_font_size("standard"), "standard");
        assert_eq!(normalize_font_size("large"), "large");
        assert_eq!(normalize_font_size("larger"), "larger");
        assert_eq!(normalize_font_size("huge"), "standard");
        assert_eq!(font_px_of("small"), 14.0);
        assert_eq!(font_px_of("standard"), 16.0);
        assert_eq!(font_px_of("large"), 18.0);
        assert_eq!(font_px_of("larger"), 20.0);
        assert_eq!(font_px_of("unknown"), 16.0);
        for tier in ["small", "standard", "large", "larger"] {
            assert!((shell_zoom_of(tier) - page_scale_of(tier)).abs() < 1e-9);
        }
        assert_eq!(shell_zoom_of("standard"), 1.0);
        assert_eq!(shell_zoom_of("larger"), 1.25);
        assert_eq!(page_scale_of("small"), 0.875);
        assert_eq!(page_scale_of("standard"), 1.0);
        assert_eq!(page_scale_of("large"), 1.125);
        assert_eq!(page_scale_of("larger"), 1.25);
    }

    #[test]
    fn settings_defaults_and_clamping() {
        let conn = mem();
        let s = load_settings(&conn);
        assert_eq!(s.loaded_cap, 7);
        assert_eq!(s.warm_min, 3);
        assert_eq!(s.cold_min, 15);
        assert_eq!(s.cache_quota_mb, 1024);
        assert!(s.whitelist.is_empty());
        assert_eq!(s.search_engine, "bing");
        assert!(!s.sidebar_collapsed);
        assert_eq!(s.history_days, 180);
        assert_eq!(s.font_size, "standard");
        assert_eq!(s.download_dir, "");
        assert!(!s.download_dir_custom);
        assert!(!s.download_ask);

        set_setting(&conn, "loaded_cap", "999").unwrap();
        set_setting(&conn, "warm_min", "0").unwrap();
        set_setting(&conn, "cold_min", "1").unwrap();
        set_setting(&conn, "cache_quota_mb", "999999").unwrap();
        set_setting(&conn, "font_size", "bogus").unwrap();
        set_setting(&conn, "sidebar_collapsed", "1").unwrap();
        set_setting(&conn, "whitelist", r#"["github.com","example.com"]"#).unwrap();
        let s = load_settings(&conn);
        assert_eq!(s.loaded_cap, 24);
        assert_eq!(s.warm_min, 1);
        assert_eq!(s.cold_min, 2);
        assert_eq!(s.cache_quota_mb, 16384);
        assert_eq!(s.font_size, "standard");
        assert!(s.sidebar_collapsed);
        assert_eq!(
            s.whitelist,
            vec!["github.com".to_string(), "example.com".to_string()]
        );

        // Download directory: only absolute paths stick (a relative or
        // garbage value falls back to the platform default), ask flag is 1/0.
        let dir = if cfg!(windows) { r"C:\Users\me\Files" } else { "/home/me/Files" };
        set_setting(&conn, "download_dir", dir).unwrap();
        set_setting(&conn, "download_ask", "1").unwrap();
        let s = load_settings(&conn);
        assert_eq!(s.download_dir, dir);
        assert!(s.download_dir_custom);
        assert!(s.download_ask);
        set_setting(&conn, "download_dir", "relative/path").unwrap();
        let s = load_settings(&conn);
        assert_eq!(s.download_dir, "");
        assert!(!s.download_dir_custom);
    }

    #[test]
    fn default_workspace_has_builtin_groups() {
        let conn = mem();
        let (ws, name): (String, String) = conn
            .query_row(
                "SELECT id, name FROM workspaces ORDER BY sort ASC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(name, "默认工作区");
        let inbox = inbox_group_id(&conn, &ws).expect("inbox group");
        let archive = archive_group_id(&conn, &ws).expect("archive group");
        let bookmarks = bookmarks_group_id(&conn, &ws).expect("bookmarks group");
        assert_ne!(inbox, archive);
        assert_ne!(bookmarks, archive);
        let inbox_name: String = conn
            .query_row("SELECT name FROM groups WHERE id = ?1", params![inbox], |r| r.get(0))
            .unwrap();
        assert_eq!(inbox_name, "默认分组");
        let (bm_name, sort, collapsed): (String, i64, i64) = conn
            .query_row(
                "SELECT name, sort, collapsed FROM groups WHERE id = ?1",
                params![bookmarks],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((bm_name.as_str(), sort, collapsed), ("收藏", 500, 1));
    }

    #[test]
    fn archived_favorites_migrate_into_bookmarks_group() {
        let conn = mem();
        let ws: String = conn
            .query_row("SELECT id FROM workspaces LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let archive = archive_group_id(&conn, &ws).unwrap();
        let now = now_ms();
        // 模拟旧数据：已归档的收藏页 + 导入产生的书签目录（目录 retained=0）。
        conn.execute(
            "INSERT INTO nodes (id, workspace_id, group_id, url, norm_url, title, state,
                 retained, created_at, accessed_at, archived_at)
             VALUES ('n_fav', ?1, ?2, 'https://a.example/', 'a.example', 'A', 'archived',
                 1, ?3, ?3, ?3)",
            params![ws, archive, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO nodes (id, workspace_id, group_id, url, norm_url, title, state,
                 retained, kind, created_at, accessed_at, archived_at)
             VALUES ('n_dir', ?1, ?2, '', '', '技术', 'archived',
                 0, 'folder', ?3, ?3, ?3)",
            params![ws, archive, now],
        )
        .unwrap();
        // 固定但未收藏的归档节点应留在已归档。
        conn.execute(
            "INSERT INTO nodes (id, workspace_id, group_id, url, norm_url, title, state,
                 retained, created_at, accessed_at, archived_at)
             VALUES ('n_pin', ?1, ?2, 'https://b.example/', 'b.example', 'B', 'archived',
                 0, ?3, ?3, ?3)",
            params![ws, archive, now],
        )
        .unwrap();

        ensure_bookmarks_group(&conn, &ws).unwrap();
        let bookmarks = bookmarks_group_id(&conn, &ws).unwrap();
        let group_of = |id: &str| -> String {
            conn.query_row("SELECT group_id FROM nodes WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(group_of("n_fav"), bookmarks);
        assert_eq!(group_of("n_dir"), bookmarks);
        assert_eq!(group_of("n_pin"), archive);

        // 幂等：重复执行不会再建一个收藏分组。
        ensure_bookmarks_group(&conn, &ws).unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM groups WHERE workspace_id = ?1 AND kind = 'bookmarks'",
                params![ws],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }
}

/// Turn whatever the user typed in the address bar into a navigable URL.
pub fn resolve_input(input: &str, engine: &str) -> Option<String> {
    let v = input.trim();
    if v.is_empty() {
        return None;
    }
    let lower = v.to_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("data:")
        || lower.starts_with("about:")
    {
        return Some(v.to_string());
    }
    if !v.contains(char::is_whitespace) {
        // localhost / IP / domain-like input
        let host_part = v.split('/').next().unwrap_or(v);
        let host_only = host_part.split(':').next().unwrap_or(host_part);
        let is_local = host_only == "localhost" || host_only.starts_with("127.0.0.1");
        let is_ip = host_only.chars().all(|c| c.is_ascii_digit() || c == '.') && host_only.matches('.').count() == 3;
        let is_domain = host_only.contains('.')
            && !host_only.starts_with('.')
            && !host_only.ends_with('.')
            && host_only
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_');
        if is_local {
            return Some(format!("http://{}", v));
        }
        if is_ip || is_domain {
            return Some(format!("https://{}", v));
        }
    }
    let q: String = url::form_urlencoded::byte_serialize(v.as_bytes()).collect();
    let base = match engine {
        "google" => "https://www.google.com/search?q=",
        "duckduckgo" => "https://duckduckgo.com/?q=",
        "baidu" => "https://www.baidu.com/s?wd=",
        _ => "https://www.bing.com/search?q=",
    };
    Some(format!("{}{}", base, q))
}
