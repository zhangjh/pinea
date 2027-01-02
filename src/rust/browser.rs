use crate::db::*;
use crate::gc;
use crate::perm::{self, PendingPerm};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use crate::shell::Shell;
use crate::shell::webview::{self, TabSpec};

/// Base shell layout in CSS px at shell zoom 1.0. The effective shell zoom
/// (font-size tier × start-page zoom) is applied to the shell webview, so the
/// child page webviews must use these values multiplied by `Core::ui_zoom`.
pub const TOPBAR_H: f64 = 48.0;
pub const SIDEBAR_W: f64 = 288.0;
/// 右侧 AI 面板宽度（CSS 变量 `--ai-panel-w` 同值，按 ui_zoom 缩放）。
pub const AI_PANEL_W: f64 = 380.0;
pub const AI_PANEL_W_MIN: f64 = 280.0;
pub const AI_PANEL_W_MAX: f64 = 760.0;

/// Synthetic workspace id for the incognito session. It never appears in the
/// `workspaces` table; the session and its tabs live only in `Core` memory.
pub const INCOGNITO_WS: &str = "__incognito__";
/// Synthetic group id holding every incognito tab.
pub const INCOGNITO_GROUP: &str = "__incognito_group__";

/// Base window minimum in logical px (matches shell/window.rs).
pub const WINDOW_MIN_W: f64 = 1040.0;
pub const WINDOW_MIN_H: f64 = 660.0;
/// Narrowest shell viewport (CSS px) that still fits the sidebar plus the
/// compact topbar. The shell zoom shrinks the CSS viewport, so the logical
/// window minimum is raised with the font-size tier to preserve that width.
const MIN_SHELL_CSS_W: f64 = 700.0;

fn min_window_width(font_tier: &str) -> f64 {
    WINDOW_MIN_W.max(MIN_SHELL_CSS_W * crate::db::shell_zoom_of(font_tier))
}

/// Start-page shell zoom stored in hundredths so the 0.1-step shortcuts stay
/// stable across repeated presses. The effective shell zoom additionally
/// includes the font-size-tier factor.
static SHELL_ZOOM: AtomicU64 = AtomicU64::new(100);

/// Effective zoom for the shell webview: font-size tier × start-page zoom.
fn shell_effective_zoom(font_tier: &str) -> f64 {
    crate::db::shell_zoom_of(font_tier) * (SHELL_ZOOM.load(Ordering::Relaxed) as f64 / 100.0)
}

/// Effective zoom for a page webview: per-tab zoom × font-size tier scale.
/// 16px default pages therefore render at 14/16/18/20px for the four tiers.
fn effective_page_zoom(tab_zoom: f64, page_scale: f64) -> f64 {
    (tab_zoom * page_scale).clamp(0.5, 3.0)
}

/// Tiny offset used before re-applying a zoom so engines that ignore an
/// identical factor still repaint at the target (see on_load_finished).
fn zoom_nudge(z: f64) -> f64 {
    if z >= 3.0 {
        z - 0.001
    } else {
        z + 0.001
    }
}

fn page_scale_of(core: &Core) -> f64 {
    crate::db::page_scale_of(&load_settings(&core.db).font_size)
}

/// Minimum window width already pushed to the OS window, in hundredths of a
/// logical pixel. Seeded with the static config minimum so the startup sync is
/// a no-op unless the tier needs a wider minimum.
static APPLIED_MIN_W: AtomicU64 = AtomicU64::new((WINDOW_MIN_W * 100.0) as u64);

/// Push `Core::ui_zoom` onto the shell webview and keep the window's minimum
/// width in step with the tier's zoom. Safe to call repeatedly.
///
/// Only touches the window minimum when it actually changes: tao implements
/// `set_min_inner_size` by re-applying the current inner size via
/// `SetWindowPos`, which silently drops the maximized state on Windows.
pub fn apply_shell_zoom(shell: &Shell) {
    let (zoom, min_w) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let min_w = min_window_width(&load_settings(&core.db).font_size);
        (core.ui_zoom, min_w)
    };
    let min_key = (min_w * 100.0).round() as u64;
    if APPLIED_MIN_W.load(Ordering::Relaxed) != min_key {
        APPLIED_MIN_W.store(min_key, Ordering::Relaxed);
        crate::shell::window::set_min_inner_size(shell, min_w, WINDOW_MIN_H);
    }
    shell.set_zoom("main", zoom);
}

/// Re-apply the effective zoom to every loaded page webview, e.g. after the
/// font-size tier changes, so open pages resize without waiting for a reload.
fn reapply_all_page_zooms(shell: &Shell) {
    let entries: Vec<(String, f64)> = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let scale = page_scale_of(&core);
        core.tabs
            .iter()
            .filter_map(|(id, rt)| {
                rt.label
                    .clone()
                    .map(|label| (label, effective_page_zoom(core.tab_zoom(id), scale)))
            })
            .collect()
    };
    for (label, z) in entries {
        shell.set_zoom(&label, z);
    }
}

#[derive(Clone, Debug)]
pub struct Runtime {
    pub label: Option<String>,
    pub restore: u32,
    pub state: String,
    pub hidden_since: Option<i64>,
    pub current_url: String,
    pub url_seq: Vec<String>,
    pub url_idx: usize,
    pub loading: bool,
    /// Whether the page webview has been turned visible at least once. New
    /// webviews start hidden (the shell shows a skeleton) until the first
    /// document is ready; reactivating a tab that was already shown must not
    /// flash the skeleton again.
    pub revealed: bool,
    pub media: bool,
    /// Page holds an active camera/microphone capture (video calls): a GC root
    /// while true, so a meeting never loses its device stream to a reload.
    pub capture: bool,
    pub dirty: bool,
    pub scroll_y: i64,
    pub downloading: bool,
    /// When the tab was last rebuilt from its cold descriptor. The GC keeps a
    /// restored tab alive for a grace period so it is not reaped immediately.
    pub restored_at: i64,
    pub suppress_push_until: i64,
    pub nav_streak: u32,
    pub nav_streak_at: i64,
    pub load_started_at: i64,
    /// Per-webview bridge key token (also embedded in KEYS_JS). Kept here so
    /// the debug E2E driver can replay the real `pinea-bridge://key` path.
    pub key_token: Option<String>,
    /// Per-webview token embedded in the window.close shim (script-opened tabs).
    pub close_token: Option<String>,
    /// True when the tab was created by a page's window.open / target=_blank.
    pub script_opened: bool,
    /// Row id of the history entry for the current document, used to backfill
    /// the title and to collapse reloads into the same visit.
    pub last_history_id: Option<i64>,
    /// Incognito tabs are runtime-only: no `nodes`/`history`/`closed_tabs`
    /// rows, no persisted zoom/scroll/title. The fields below carry the
    /// metadata a normal tab reads back from its node row.
    pub incognito: bool,
    pub title: String,
    pub zoom: f64,
    pub parent_id: Option<String>,
    pub created_at: i64,
    pub accessed_at: i64,
}

impl Runtime {
    pub fn from_node(n: &NodeRow) -> Self {
        let mut seq = n.url_seq.clone();
        if seq.is_empty() {
            seq.push(n.url.clone());
        }
        let idx = n.url_idx.min(seq.len().saturating_sub(1));
        Runtime {
            label: None,
            restore: 0,
            state: "cold".into(),
            hidden_since: None,
            current_url: n.url.clone(),
            url_seq: seq,
            url_idx: idx,
            loading: false,
            revealed: false,
            media: false,
            capture: false,
            dirty: false,
            scroll_y: n.scroll_y,
            downloading: false,
            restored_at: 0,
            suppress_push_until: 0,
            nav_streak: 0,
            nav_streak_at: 0,
            load_started_at: 0,
            key_token: None,
            close_token: None,
            script_opened: false,
            last_history_id: None,
            incognito: false,
            title: n.title.clone(),
            zoom: n.zoom,
            parent_id: n.parent_id.clone(),
            created_at: n.created_at,
            accessed_at: n.accessed_at,
        }
    }

    pub fn incognito(url: &str, parent_id: Option<String>, now: i64) -> Self {
        Runtime {
            label: None,
            restore: 0,
            state: "cold".into(),
            hidden_since: None,
            current_url: url.to_string(),
            url_seq: vec![url.to_string()],
            url_idx: 0,
            loading: false,
            revealed: false,
            media: false,
            capture: false,
            dirty: false,
            scroll_y: 0,
            downloading: false,
            restored_at: 0,
            suppress_push_until: 0,
            nav_streak: 0,
            nav_streak_at: 0,
            load_started_at: 0,
            key_token: None,
            close_token: None,
            script_opened: false,
            last_history_id: None,
            incognito: true,
            title: domain_of(url),
            zoom: 1.0,
            parent_id,
            created_at: now,
            accessed_at: now,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct PageCtx {
    pub tab_id: String,
    pub link: String,
    pub img: String,
    pub has_sel: bool,
}

/// One incognito session: everything that must die with the workspace.
/// Downloads keep only an in-memory record (the file itself stays on disk,
/// matching Chrome); permission decisions are remembered for the session
/// only and never reach `site_permissions`.
pub struct IncognitoSession {
    pub downloads: Vec<DownloadView>,
    /// Download id -> originating tab id, so a late finish event is matched
    /// to the session record by origin, not by URL alone.
    pub download_tabs: HashMap<i64, String>,
    pub perm_decisions: HashMap<(String, String), bool>,
    pub next_download_id: i64,
}

impl IncognitoSession {
    fn new() -> Self {
        IncognitoSession {
            downloads: Vec::new(),
            download_tabs: HashMap::new(),
            perm_decisions: HashMap::new(),
            // Negative ids cannot collide with `downloads` row ids.
            next_download_id: -1,
        }
    }
}

pub struct Core {
    pub db: rusqlite::Connection,
    pub tabs: HashMap<String, Runtime>,
    pub active: HashMap<String, Option<String>>,
    pub workspace: String,
    pub label_map: HashMap<String, String>,
    pub overlay: bool,
    pub sidebar_w: f64,
    /// 右侧 AI 面板占用的宽度（0 = 面板关闭）；页面 webview 右侧让出该宽度。
    pub ai_panel_w: f64,
    /// 拖动调整后的面板基准宽度（CSS px），字号缩放时据此重算 ai_panel_w。
    pub ai_panel_base_w: f64,
    /// Effective zoom of the shell webview (font-size tier × start-page zoom).
    /// Multiplies TOPBAR_H / SIDEBAR_W when positioning child page webviews.
    pub ui_zoom: f64,
    pub mem: MemStats,
    pub mem_budget_mb: f64,
    /// Last time the memory budget reaped a tab (ms, 0 = never). Enforces the
    /// budget without emptying the session while the engine still reports the
    /// pre-cold RSS (see `gc::MEM_REAP_COOLDOWN_MS`).
    pub mem_reaped_at: i64,
    pub pending_ctx: Option<PageCtx>,
    pub fullscreen: bool,
    pub pending_perms: HashMap<String, PendingPerm>,
    pub perm_grants: HashMap<String, std::collections::HashSet<String>>,
    /// Last time the history table was pruned, throttles the GC sweep.
    pub last_history_prune: i64,
    /// Measured WebView data-directory usage in MB (cache-quota sweep).
    pub cache_mb: f64,
    /// Last time the data directory was measured (ms, 0 = never).
    pub cache_checked_at: i64,
    /// Last time the HTTP cache was cleared for exceeding the quota.
    pub cache_cleared_at: i64,
    /// The single incognito session, if one is open.
    pub incognito: Option<IncognitoSession>,
    /// Last normal workspace, so closing incognito returns where the user was.
    pub prev_workspace: Option<String>,
    /// Recently closed incognito tab ids. Webview callbacks (downloads,
    /// permissions) can arrive after the runtime tab is gone; without this
    /// tombstone they would fall through to the normal, persisted paths.
    pub closed_incognito_tabs: VecDeque<String>,
    /// `(tab_id, url)` for incognito downloads still in flight when their
    /// tab/session closed, so a late finish event cannot update a normal
    /// download record or surface a filename toast.
    pub closed_incognito_downloads: VecDeque<(String, String)>,
    /// 内置密码保险库（design.md §7.4）。默认无落盘路径，`shell::run` 挂载
    /// 应用数据目录下的 `vault.db`。
    pub vault: crate::vault::Vault,
}

pub struct AppState(pub Mutex<Core>);

impl Core {
    pub fn new(db: rusqlite::Connection) -> Self {
        let settings = load_settings(&db);
        let ws: String = db
            .query_row(
                "SELECT id FROM workspaces ORDER BY sort ASC, created_at ASC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap_or_default();
        let workspace = get_setting(&db, "active_workspace")
            .filter(|w| {
                db.query_row(
                    "SELECT 1 FROM workspaces WHERE id = ?1",
                    params![w],
                    |_| Ok(()),
                )
                .optional()
                .ok()
                .flatten()
                .is_some()
            })
            .unwrap_or(ws);
        let ui_zoom = shell_effective_zoom(&settings.font_size);
        let sidebar_w = if settings.sidebar_collapsed {
            0.0
        } else {
            SIDEBAR_W * ui_zoom
        };
        Core {
            db,
            tabs: HashMap::new(),
            active: HashMap::new(),
            workspace,
            label_map: HashMap::new(),
            overlay: false,
            sidebar_w,
            ai_panel_w: 0.0,
            ai_panel_base_w: AI_PANEL_W,
            ui_zoom,
            mem: MemStats::default(),
            mem_budget_mb: 0.0,
            mem_reaped_at: 0,
            pending_ctx: None,
            fullscreen: false,
            pending_perms: HashMap::new(),
            perm_grants: HashMap::new(),
            last_history_prune: 0,
            cache_mb: 0.0,
            cache_checked_at: 0,
            cache_cleared_at: 0,
            incognito: None,
            prev_workspace: None,
            closed_incognito_tabs: VecDeque::new(),
            closed_incognito_downloads: VecDeque::new(),
            vault: crate::vault::Vault::new(None),
        }
    }

    pub fn active_id(&self) -> Option<String> {
        self.active.get(&self.workspace).cloned().flatten()
    }

    pub fn sidebar_collapsed(&self) -> bool {
        self.sidebar_w <= 0.5
    }

    pub fn is_incognito_tab(&self, id: &str) -> bool {
        self.tabs.get(id).map(|rt| rt.incognito).unwrap_or(false)
    }

    pub fn in_incognito(&self) -> bool {
        self.workspace == INCOGNITO_WS
    }

    /// Incognito tab ids in creation order (the tree order for the session).
    pub fn incognito_tab_ids(&self) -> Vec<String> {
        let mut ids: Vec<(i64, String)> = self
            .tabs
            .iter()
            .filter(|(_, rt)| rt.incognito)
            .map(|(id, rt)| (rt.created_at, id.clone()))
            .collect();
        ids.sort();
        ids.into_iter().map(|(_, id)| id).collect()
    }

    /// Dedupe lookup scoped to the incognito session only.
    pub fn find_incognito_by_norm(&self, norm: &str) -> Option<String> {
        self.tabs
            .iter()
            .find(|(_, rt)| rt.incognito && normalize_url(&rt.current_url) == norm)
            .map(|(id, _)| id.clone())
    }

    pub fn ensure_incognito(&mut self) {
        if self.incognito.is_none() {
            self.incognito = Some(IncognitoSession::new());
        }
    }

    pub fn loaded_incognito_ids(&self) -> Vec<String> {
        self.tabs
            .iter()
            .filter(|(_, rt)| rt.incognito && rt.label.is_some())
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn is_last_loaded_incognito(&self, id: &str) -> bool {
        self.is_incognito_tab(id)
            && self
                .tabs
                .get(id)
                .map(|rt| rt.label.is_some())
                .unwrap_or(false)
            && self.loaded_incognito_ids().len() == 1
    }

    /// On Windows the InPrivate profile is released when its last
    /// controller closes, so one loaded incognito webview must stay alive
    /// for the whole session (macOS instead retains the shared
    /// non-persistent store). The most recently used loaded tab is the
    /// keeper; GC treats it as a root.
    pub fn incognito_keeper_id(&self) -> Option<String> {
        self.tabs
            .iter()
            .filter(|(_, rt)| rt.incognito && rt.label.is_some())
            .max_by_key(|(_, rt)| rt.accessed_at)
            .map(|(id, _)| id.clone())
    }

    pub fn remember_closed_incognito_tab(&mut self, id: &str) {
        if !self.closed_incognito_tabs.iter().any(|x| x == id) {
            self.closed_incognito_tabs.push_back(id.to_string());
        }
        while self.closed_incognito_tabs.len() > 128 {
            self.closed_incognito_tabs.pop_front();
        }
        if let Some(session) = self.incognito.as_ref() {
            for d in session.downloads.iter().filter(|d| {
                d.state == "downloading"
                    && session.download_tabs.get(&d.id).map(|t| t.as_str()) == Some(id)
            }) {
                let pair = (id.to_string(), d.url.clone());
                if !self.closed_incognito_downloads.contains(&pair) {
                    self.closed_incognito_downloads.push_back(pair);
                }
            }
        }
        while self.closed_incognito_downloads.len() > 128 {
            self.closed_incognito_downloads.pop_front();
        }
    }

    pub fn was_closed_incognito_tab(&self, id: &str) -> bool {
        self.closed_incognito_tabs.iter().any(|x| x == id)
    }

    /// Drop pending permission prompts / context-menu state / document
    /// grants for tabs that are going away. Returns prompt tokens so the
    /// caller can tell the shell to dismiss them.
    pub fn forget_tab_ephemera(&mut self, ids: &[String], labels: &[String]) -> Vec<String> {
        let tokens: Vec<String> = self
            .pending_perms
            .iter()
            .filter(|(_, p)| ids.contains(&p.tab_id))
            .map(|(token, _)| token.clone())
            .collect();
        for token in &tokens {
            self.pending_perms.remove(token);
        }
        if self
            .pending_ctx
            .as_ref()
            .map(|ctx| ids.contains(&ctx.tab_id))
            .unwrap_or(false)
        {
            self.pending_ctx = None;
        }
        for label in labels {
            self.perm_grants.remove(label);
        }
        tokens
    }

    /// Zoom for a tab wherever it is stored (node row or runtime).
    pub fn tab_zoom(&self, id: &str) -> f64 {
        match self.tabs.get(id) {
            Some(rt) if rt.incognito => rt.zoom,
            _ => get_node(&self.db, id).map(|n| n.zoom).unwrap_or(1.0),
        }
    }
}

pub fn bounds_for(shell: &Shell, sidebar_w: f64, ui_zoom: f64) -> (f64, f64, f64, f64) {
    let info = shell.window_info();
    let panel_w = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.ai_panel_w
    };
    let w = info.width;
    let h = info.height;
    let top_h = TOPBAR_H * ui_zoom;
    let content_h = (h - top_h).max(120.0);
    // Windows: a docked DevTools panel (bottom of the content area) takes its
    // share of the height, so the page webview tiles with it instead of being
    // covered. No dock on other platforms (macOS docks inside the page
    // webview itself; Linux opens a separate inspector window).
    let dock_h = match shell.devtools_dock() {
        Some(d) => crate::shell::devtools::dock_height(content_h, info.scale, d.ratio),
        None => 0.0,
    };
    (
        sidebar_w,
        top_h,
        (w - sidebar_w - panel_w).max(120.0),
        (content_h - dock_h).max(120.0),
    )
}

pub fn snapshot_now(shell: &Shell) -> Snapshot {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    build_snapshot(&core)
}

pub fn emit_state(shell: &Shell) {
    let snap = snapshot_now(shell);
    let _ = shell.emit("state-changed", snap);
}

pub fn emit_permission_cancelled(shell: &Shell, tokens: Vec<String>) {
    if !tokens.is_empty() {
        let _ = shell.emit("permission-cancelled", tokens);
    }
}

pub fn emit_toast(shell: &Shell, kind: &str, title: &str, text: &str) {
    let _ = shell.emit(
        "toast",
        serde_json::json!({ "kind": kind, "title": title, "text": text }),
    );
}

/// Download-finished toast with actions: the UI renders 打开文件 /
/// 打开所在文件夹 buttons that call back into `open_download_path`.
/// Action toasts stay up longer than plain ones (see app.js `toast`).
pub fn emit_download_toast(shell: &Shell, filename: &str, path: &str) {
    let _ = shell.emit(
        "toast",
        serde_json::json!({
            "kind": "success",
            "title": "下载完成",
            "text": filename,
            "actions": [
                { "id": "open-download", "label": "打开文件", "path": path },
                { "id": "reveal-download", "label": "打开所在文件夹", "path": path },
            ],
        }),
    );
}

pub fn build_snapshot(core: &Core) -> Snapshot {
    let in_incognito = core.in_incognito();
    let mut workspaces: Vec<Workspace> = {
        let mut stmt = core
            .db
            .prepare("SELECT id, name, color, isolated, sort FROM workspaces ORDER BY sort ASC, created_at ASC")
            .unwrap();
        let rows = stmt
            .query_map([], |r| {
                Ok(Workspace {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color: r.get(2)?,
                    isolated: r.get::<_, i64>(3)? != 0,
                    sort: r.get(4)?,
                    incognito: false,
                })
            })
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };
    if core.incognito.is_some() {
        workspaces.push(Workspace {
            id: INCOGNITO_WS.to_string(),
            name: "无痕".into(),
            color: "slate".into(),
            isolated: true,
            sort: i64::MAX,
            incognito: true,
        });
    }

    let ws_name: String = workspaces
        .iter()
        .find(|w| w.id == core.workspace)
        .map(|w| w.name.clone())
        .unwrap_or_default();

    // 侧栏状态以运行态为准：悬停预载、从未显示过的隐藏 webview 单独标成
    // `preload`，不冒充活跃；当前标签即便首个文档还没加载完也不算预载。
    let active_id = core.active_id();
    let view_state = |id: &str, rt: &Runtime| -> String {
        if rt.label.is_some() && !rt.revealed && active_id.as_deref() != Some(id) {
            "preload".into()
        } else {
            rt.state.clone()
        }
    };

    // Incognito tabs have no node rows; their views come from runtime state.
    let incognito_views: Vec<NodeView> = if in_incognito {
        core.incognito_tab_ids()
            .iter()
            .filter_map(|id| {
                let rt = core.tabs.get(id)?;
                Some(NodeView {
                    id: id.clone(),
                    workspace_id: INCOGNITO_WS.to_string(),
                    group_id: INCOGNITO_GROUP.to_string(),
                    parent_id: rt.parent_id.clone(),
                    kind: "tab".into(),
                    collapsed: false,
                    url: rt.current_url.clone(),
                    title: if rt.title.is_empty() {
                        domain_of(&rt.current_url)
                    } else {
                        rt.title.clone()
                    },
                    domain: domain_of(&rt.current_url),
                    // Never let the shell fetch a favicon for an incognito
                    // host: that request would leave the private store.
                    favicon: String::new(),
                    state: view_state(id, rt),
                    pinned: false,
                    retained: false,
                    zoom: rt.zoom,
                    created_at: rt.created_at,
                    accessed_at: rt.accessed_at,
                    archived_at: None,
                    visit_count: 1,
                    loading: rt.loading,
                    can_back: rt.url_idx > 0,
                    can_forward: rt.url_idx + 1 < rt.url_seq.len(),
                    path: "无痕 / 无痕标签".into(),
                    incognito: true,
                })
            })
            .collect()
    } else {
        Vec::new()
    };

    let group_rows: Vec<(String, String, String, String, bool)> = if in_incognito {
        Vec::new()
    } else {
        let mut stmt = core
            .db
            .prepare("SELECT id, name, kind, workspace_id, collapsed FROM groups WHERE workspace_id = ?1 ORDER BY sort ASC, created_at ASC")
            .unwrap();
        let rows = stmt
            .query_map(params![core.workspace], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };

    let mut nodes: Vec<NodeRow> = if in_incognito {
        Vec::new()
    } else {
        let mut stmt = core
            .db
            .prepare("SELECT * FROM nodes WHERE workspace_id = ?1 ORDER BY created_at ASC")
            .unwrap();
        let rows = stmt.query_map(params![core.workspace], NodeRow::from_row).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };
    nodes.sort_by_key(|n| n.created_at);

    let group_name = |gid: &str| -> String {
        group_rows
            .iter()
            .find(|g| g.0 == gid)
            .map(|g| g.1.clone())
            .unwrap_or_else(|| "默认分组".into())
    };

    // Sidebar state must match the live runtime, not the persisted row:
    // preloaded tabs and tabs whose DB write lagged behind still show `cold`
    // in the nodes table while they actually hold a running webview.
    let effective_state = |n: &NodeRow| -> String {
        if let Some(rt) = core.tabs.get(&n.id) {
            if rt.label.is_some() {
                return view_state(&n.id, rt);
            }
        }
        if n.state == "archived" {
            "archived".into()
        } else {
            "cold".into()
        }
    };

    let to_view = |n: &NodeRow| -> NodeView {
        let rt = core.tabs.get(&n.id);
        let (loading, can_back, can_forward) = match rt {
            Some(r) => (r.loading, r.url_idx > 0, r.url_idx + 1 < r.url_seq.len()),
            None => (false, n.url_idx > 0, n.url_idx + 1 < n.url_seq.len()),
        };
        NodeView {
            id: n.id.clone(),
            workspace_id: n.workspace_id.clone(),
            group_id: n.group_id.clone(),
            parent_id: n.parent_id.clone(),
            kind: n.kind.clone(),
            collapsed: n.collapsed,
            url: n.url.clone(),
            title: if n.title.is_empty() {
                domain_of(&n.url)
            } else {
                n.title.clone()
            },
            domain: domain_of(&n.url),
            favicon: favicon_of(&n.url),
            state: effective_state(n),
            pinned: n.pinned,
            retained: n.retained,
            zoom: n.zoom,
            created_at: n.created_at,
            accessed_at: n.accessed_at,
            archived_at: n.archived_at,
            visit_count: n.visit_count,
            loading,
            can_back,
            can_forward,
            path: format!("{} / {}", ws_name, group_name(&n.group_id)),
            incognito: false,
        }
    };

    let pinned: Vec<NodeView> = if in_incognito {
        Vec::new()
    } else {
        nodes
            .iter()
            .filter(|n| n.pinned && n.state != "archived")
            .map(&to_view)
            .collect()
    };

    let groups: Vec<GroupView> = if in_incognito {
        vec![GroupView {
            id: INCOGNITO_GROUP.to_string(),
            workspace_id: INCOGNITO_WS.to_string(),
            name: "无痕标签".into(),
            kind: "incognito".into(),
            collapsed: false,
            nodes: incognito_views.clone(),
        }]
    } else {
        group_rows
            .iter()
            .map(|(gid, name, kind, wsid, collapsed)| GroupView {
                id: gid.clone(),
                workspace_id: wsid.clone(),
                name: name.clone(),
                kind: kind.clone(),
                collapsed: *collapsed,
                nodes: nodes
                    .iter()
                    .filter(|n| &n.group_id == gid && !(n.pinned && n.state != "archived"))
                    .map(&to_view)
                    .collect(),
            })
            .collect()
    };

    let count_state = |state: &str| -> usize {
        if in_incognito {
            incognito_views.iter().filter(|n| n.state == state).count()
        } else {
            // 归档组里的书签目录节点不是标签，不能计入活跃/归档等计数。
            nodes
                .iter()
                .filter(|n| n.kind != "folder" && effective_state(n) == state)
                .count()
        }
    };

    // Downloads and recently-closed are scoped to the session: incognito
    // shows only its own in-memory download records and no closed tabs, and
    // the normal workspace never sees incognito downloads.
    let downloads: Vec<DownloadView> = if in_incognito {
        core.incognito
            .as_ref()
            .map(|s| s.downloads.iter().rev().take(20).cloned().collect())
            .unwrap_or_default()
    } else {
        let mut stmt = core
            .db
            .prepare("SELECT id, url, filename, path, state, created_at FROM downloads ORDER BY created_at DESC LIMIT 20")
            .unwrap();
        let rows = stmt
            .query_map([], |r| {
                let filename: String = r.get(2)?;
                let url: String = r.get(1)?;
                let (risk, risk_reason) = download_risk(&filename, &url);
                Ok(DownloadView {
                    id: r.get(0)?,
                    url,
                    filename,
                    path: r.get(3)?,
                    state: r.get(4)?,
                    created_at: r.get(5)?,
                    risk: risk.to_string(),
                    risk_reason,
                })
            })
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };

    let closed_tabs: Vec<ClosedTabView> = if in_incognito {
        Vec::new()
    } else {
        let mut stmt = core
            .db
            .prepare("SELECT id, url, title, closed_at FROM closed_tabs ORDER BY closed_at DESC LIMIT 10")
            .unwrap();
        let rows = stmt
            .query_map([], |r| {
                let url: String = r.get(1)?;
                Ok(ClosedTabView {
                    id: r.get(0)?,
                    title: r.get(2)?,
                    domain: domain_of(&url),
                    url,
                    closed_at: r.get(3)?,
                })
            })
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };

    // The UI shows the effective download directory; the stored setting
    // keeps "" for "platform default" (see SettingsView::download_dir).
    let mut settings = load_settings(&core.db);
    settings.download_dir = effective_download_dir(&settings.download_dir)
        .to_string_lossy()
        .to_string();

    Snapshot {
        workspaces,
        active_workspace: core.workspace.clone(),
        groups,
        pinned,
        active_tab: core.active_id(),
        settings,
        budget: gc::build_budget(core),
        downloads,
        closed_tabs,
        platform: std::env::consts::OS.to_string(),
        version: crate::update::current_version().to_string(),
        engine: crate::engine::info().to_string(),
        counts: Counts {
            live: count_state("live"),
            warm: count_state("warm"),
            cold: count_state("cold"),
            archived: count_state("archived"),
        },
        incognito_active: core.incognito.is_some(),
    }
}

// ---------------------------------------------------------------------------
// Webview creation & page event handlers
// ---------------------------------------------------------------------------

fn create_webview(
    shell: &Shell,
    id: &str,
    url: &str,
    label: &str,
    zoom: f64,
    visible: bool,
) -> Result<(), String> {
    let (sidebar_w, ui_zoom, page_scale, incognito, script_opened, overlay, adblock_js) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let settings = load_settings(&core.db);
        crate::adblock::set_live_settings(
            settings.adblock_enabled,
            settings.adblock_allowlist.clone(),
        );
        (
            core.sidebar_w,
            core.ui_zoom,
            page_scale_of(&core),
            core.is_incognito_tab(id),
            core.tabs.get(id).map(|rt| rt.script_opened).unwrap_or(false),
            core.overlay,
            crate::adblock::guard_script(
                settings.adblock_enabled,
                url,
                &settings.adblock_allowlist,
            ),
        )
    };
    let bounds = bounds_for(shell, sidebar_w, ui_zoom);
    // Per-webview tokens: the key token is embedded only in KEYS_JS, the close
    // token only in the window.close shim of script-opened tabs.
    let key_token = fresh_key_token();
    let close_token = fresh_key_token();
    let spec = TabSpec {
        id: id.to_string(),
        label: label.to_string(),
        url: url.to_string(),
        effective_zoom: effective_page_zoom(zoom, page_scale),
        incognito,
        key_token: key_token.clone(),
        close_token: close_token.clone(),
        script_opened,
        bounds,
        adblock_js,
    };
    let build_label = label.to_string();
    let a = shell.clone();
    // tao/wry webviews may only be created on the main thread; the caller runs
    // on a worker thread (IPC dispatch / event queue), so post and wait.
    let res = match shell.run_on_main_sync(move |ms| -> Result<(), String> {
        let crate::shell::MainState {
            window,
            webviews,
            web_context,
            ..
        } = ms;
        let window = window.as_ref().ok_or_else(|| "主窗口不存在".to_string())?;
        let wv = webview::build_tab_webview(&a, window, spec, web_context)?;
        if overlay || !visible {
            // Keep background-created (preload) and not-yet-painted tabs
            // hidden: the shell's skeleton stays visible instead of a blank
            // white page until the first document is ready.
            webview::set_page_visible(&wv, false);
        }
        webviews.insert(build_label, wv);
        Ok(())
    }) {
        Some(r) => r,
        None => Err("主线程调度失败".to_string()),
    };
    res?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if let Some(rt) = core.tabs.get_mut(id) {
            rt.key_token = Some(key_token);
            rt.close_token = Some(close_token);
        }
    }
    Ok(())
}

#[derive(Deserialize, Default)]
struct BridgeCtxMsg {
    #[serde(default)]
    link: String,
    #[serde(default)]
    img: String,
    #[serde(default)]
    sel: bool,
}

/// Page-initiated bridge events arrive as blocked `pinea-bridge://` navigations.
pub(crate) fn handle_bridge(shell: &Shell, id: &str, u: &url::Url) {
    match u.host_str() {
        Some("ctx") => handle_ctx_bridge(shell, id, u),
        Some("perm") => perm::handle_bridge(shell, id, u),
        Some("geo") => perm::handle_geo_bridge(shell, id, u),
        Some("vault") => crate::vault::autofill::handle_bridge(shell, id, u),
        Some("ai") => crate::page_ai::handle_bridge(shell, id, u),
        _ => {}
    }
}

fn fresh_key_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[derive(Deserialize, Default)]
struct BridgeKeyMsg {
    #[serde(default)]
    id: String,
    #[serde(default)]
    t: String,
}

/// `pinea-bridge://key?d={"id","t"}` from the injected KEYS_JS listener.
///
/// The token is generated per webview and only embedded in the injected
/// script's closure, so page script cannot forge bridge navigations.
pub(crate) fn handle_key_bridge(shell: &Shell, expect_token: &str, u: &url::Url) {
    let raw = u
        .query_pairs()
        .find(|(k, _)| k == "d")
        .map(|(_, v)| v.to_string())
        .unwrap_or_default();
    let msg: BridgeKeyMsg = serde_json::from_str(&raw).unwrap_or_default();
    if msg.t != expect_token || msg.id.is_empty() {
        return;
    }
    let s = shell.clone();
    crate::shell::runtime::spawn_blocking(move || crate::handle_menu(&s, &msg.id));
}

fn handle_ctx_bridge(shell: &Shell, id: &str, u: &url::Url) {
    let raw = u
        .query_pairs()
        .find(|(k, _)| k == "d")
        .map(|(_, v)| v.to_string())
        .unwrap_or_default();
    let msg: BridgeCtxMsg = serde_json::from_str(&raw).unwrap_or_default();
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.pending_ctx = Some(PageCtx {
            tab_id: id.to_string(),
            link: msg.link,
            img: msg.img,
            has_sel: msg.sel,
        });
    }
    let s = shell.clone();
    crate::shell::runtime::spawn_blocking(move || {
        crate::ctxmenu::show_page_menu(&s);
    });
}

/// `pinea-bridge://close?d={"t"}` from the injected window.close shim.
/// Only honoured for script-opened tabs whose per-webview token matches;
/// closes through the normal tab-close path (never destroys the OS window).
pub fn handle_close_bridge(shell: &Shell, label: &str, expect_token: &str, u: &url::Url) {
    let raw = u
        .query_pairs()
        .find(|(k, _)| k == "d")
        .map(|(_, v)| v.to_string())
        .unwrap_or_default();
    let msg: BridgeKeyMsg = serde_json::from_str(&raw).unwrap_or_default();
    if msg.t != expect_token {
        return;
    }
    let tab_id = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.label_map.get(label).cloned().and_then(|id| {
            let ok = core
                .tabs
                .get(&id)
                .map(|rt| rt.script_opened && rt.label.as_deref() == Some(label))
                .unwrap_or(false);
            if ok { Some(id) } else { None }
        })
    };
    if let Some(id) = tab_id {
        let _ = close_tab_internal(shell, &id, false);
    }
}

#[cfg(debug_assertions)]
pub fn tab_label_of(shell: &Shell, id: &str) -> Option<String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    core.tabs.get(id).and_then(|r| r.label.clone())
}

pub fn eval_in_tab(shell: &Shell, id: &str, js: &str) {
    let label = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs.get(id).and_then(|r| r.label.clone())
    };
    if let Some(label) = label {
        shell.eval(&label, js);
    }
}

pub fn print_tab(shell: &Shell, id: &str) {
    let label = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs.get(id).and_then(|r| r.label.clone())
    };
    if let Some(label) = label {
        shell.print(&label);
    }
}

/// Main-frame navigation committed. Subframe loads also pass through wry's
/// `on_navigation` hook (WKWebView calls the policy delegate for iframes too),
/// but only main-frame loads reach `on_page_load`, so tab state, history and
/// document-scoped permission grants are updated here.
pub(crate) fn on_load_started(shell: &Shell, id: &str, url: &str) {
    let now = now_ms();
    let mut changed = false;
    let mut blocked = false;
    let mut clear_grants: Option<String> = None;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let Some(rt) = core.tabs.get_mut(id) else {
            return;
        };
        let incognito = rt.incognito;
        // Guard against redirect loops (e.g. HTTPS -> HTTP bounce).
        if now - rt.nav_streak_at <= 2500 {
            rt.nav_streak += 1;
        } else {
            rt.nav_streak = 1;
            rt.nav_streak_at = now;
        }
        if rt.nav_streak > 12 {
            rt.nav_streak = 0;
            rt.nav_streak_at = 0;
            rt.loading = false;
            rt.load_started_at = 0;
            blocked = true;
        }
        if blocked {
            changed = true;
        } else {
            clear_grants = rt.label.clone();
        }
        if !blocked && url == rt.current_url {
            if !rt.loading {
                rt.loading = true;
                rt.load_started_at = now;
                changed = true;
            }
        } else if !blocked {
            if now <= rt.suppress_push_until {
                rt.suppress_push_until = 0;
            } else {
                rt.url_seq.truncate(rt.url_idx + 1);
                rt.url_seq.push(url.to_string());
                rt.url_idx = rt.url_seq.len() - 1;
            }
            rt.current_url = url.to_string();
            rt.loading = true;
            rt.load_started_at = now;
            rt.accessed_at = now;
            if incognito {
                // Runtime-only: no node row to update, no history to record.
                changed = true;
            } else {
            let seq_json = serde_json::to_string(&rt.url_seq).unwrap_or_else(|_| "[]".into());
            let idx = rt.url_idx as i64;
            let _ = core.db.execute(
                "UPDATE nodes SET url = ?1, norm_url = ?2, url_seq = ?3, url_idx = ?4, accessed_at = ?5 WHERE id = ?6",
                params![url, normalize_url(url), seq_json, idx, now, id],
            );
            if url.starts_with("http://") || url.starts_with("https://") {
                // The document title is unknown at commit time; `on_title`
                // backfills it via the returned row id.
                let hid = record_history(&core.db, url, "", now);
                if let Some(rt) = core.tabs.get_mut(id) {
                    rt.last_history_id = hid;
                }
            }
            changed = true;
            }
        }
    }
    if let Some(label) = clear_grants {
        let st = shell.state();
        st.0.lock().unwrap().perm_grants.remove(&label);
    }
    if blocked {
        stop_tab(shell, id);
        emit_state(shell);
        emit_toast(
            shell,
            "info",
            "已停止循环跳转",
            "该页面在短时间内反复重定向，已暂停加载。",
        );
        return;
    }
    if changed {
        emit_state(shell);
    }
}

pub(crate) fn on_load_finished(shell: &Shell, id: &str) {
    let (label, zoom, page_scale) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let incognito = core.is_incognito_tab(id);
        if let Some(rt) = core.tabs.get_mut(id) {
            rt.loading = false;
            rt.load_started_at = 0;
            rt.accessed_at = now_ms();
        }
        if !incognito {
            let _ = core
                .db
                .execute("UPDATE nodes SET accessed_at = ?1 WHERE id = ?2", params![now_ms(), id]);
        }
        let label = core.tabs.get(id).and_then(|r| r.label.clone());
        let zoom = core.tab_zoom(id);
        let page_scale = page_scale_of(&core);
        (label, zoom, page_scale)
    };
    // Re-apply the persisted zoom whenever a main-frame load completes, so a
    // committed navigation (reload / new page) always renders at the tab's
    // stored zoom even if the engine dropped it during the transition. The
    // tiny nudge covers engines that no-op an identical factor while the
    // renderer still paints the old zoom (WebView2Feedback#1022). On macOS
    // this is an idempotent WKWebView pageZoom re-set (macOS 11+; older
    // systems ignore the error as elsewhere). Note: loads cancelled at
    // NavigationStarting (the pinea-bridge key path) do NOT reach this hook
    // on WebView2 — zoom_internal handles that case with a delayed re-apply.
    if let Some(label) = label {
        let eff = effective_page_zoom(zoom, page_scale);
        shell.zoom_twice(&label, zoom_nudge(eff), eff);
    }
    // First document is ready: reveal the (hidden) page webview if this tab is
    // still the active one, replacing the shell's skeleton.
    reveal_tab(shell, id);
    emit_state(shell);
    crate::vault::autofill::on_tab_loaded(shell, id);
}

pub(crate) fn on_title(shell: &Shell, id: &str, title: &str) {
    let title = title.trim();
    if title.is_empty() {
        return;
    }
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core.is_incognito_tab(id) {
            // Title lives in runtime only; nothing is backfilled anywhere.
            let changed = match core.tabs.get_mut(id) {
                Some(rt) if rt.title != title => {
                    rt.title = title.to_string();
                    true
                }
                _ => false,
            };
            drop(core);
            if changed {
                emit_state(shell);
            }
            return;
        }
    }
    let changed = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let old: Option<String> = core
            .db
            .query_row("SELECT title FROM nodes WHERE id = ?1", params![id], |r| r.get(0))
            .optional()
            .ok()
            .flatten();
        if old.as_deref() == Some(title) {
            false
        } else {
            let _ = core
                .db
                .execute("UPDATE nodes SET title = ?1 WHERE id = ?2", params![title, id]);
            // History rows are written on navigation commit, before the document
            // title is known. Backfill the row this tab recorded; only fall back
            // to a URL join for session-restored tabs that never navigated here.
            let hid = core.tabs.get(id).and_then(|r| r.last_history_id);
            if let Some(hid) = hid {
                let _ = core
                    .db
                    .execute("UPDATE history SET title = ?1 WHERE id = ?2", params![title, hid]);
            } else {
                let _ = core.db.execute(
                    "UPDATE history SET title = ?1 WHERE id = (SELECT h.id FROM history h JOIN nodes n ON n.url = h.url WHERE n.id = ?2 ORDER BY h.visited_at DESC LIMIT 1)",
                    params![title, id],
                );
            }
            true
        }
    };
    if changed {
        emit_state(shell);
    }
}

fn stop_tab(shell: &Shell, id: &str) {
    let label = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs.get(id).and_then(|r| r.label.clone())
    };
    if let Some(label) = label {
        shell.eval(&label, "try { window.stop(); } catch (e) {}");
    }
}

// ---------------------------------------------------------------------------
// Navigation & tab lifecycle (internal)
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpenOpts {
    pub parent_id: Option<String>,
    pub force_new: bool,
    pub group_id: Option<String>,
    pub workspace_id: Option<String>,
    /// Open in the incognito workspace (starting the session if needed).
    #[serde(default)]
    pub incognito: bool,
    /// Explicitly open in a normal workspace even when the parent tab or the
    /// current workspace is incognito (the "open in normal workspace" action).
    #[serde(default)]
    pub force_normal: bool,
    /// True for tabs opened from a page (window.open / target=_blank); they
    /// get the window.close bridge shim.
    #[serde(default)]
    pub script_opened: bool,
}

pub fn open_url_internal(shell: &Shell, raw: &str, opts: OpenOpts) -> Result<Snapshot, String> {
    let resolved = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let engine = get_setting(&core.db, "search_engine").unwrap_or_else(|| "bing".into());
        resolve_input(raw, &engine).ok_or_else(|| "地址为空".to_string())?
    };

    // Incognito routing: explicit request, an incognito parent tab, or
    // opening from the incognito start page. `force_normal` is the explicit
    // escape hatch and wins over all three.
    let want_incognito = if opts.force_normal {
        false
    } else if opts.incognito {
        true
    } else {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        opts.parent_id
            .as_deref()
            .map(|pid| core.is_incognito_tab(pid))
            .unwrap_or(false)
            || (opts.workspace_id.is_none() && core.in_incognito())
    };
    if want_incognito {
        return open_incognito_url_internal(shell, &resolved, &opts);
    }

    let target_id: String;
    let mut existing: Option<String> = None;
    let now = now_ms();
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let ws = opts
            .workspace_id
            .clone()
            .filter(|w| {
                core.db
                    .query_row("SELECT 1 FROM workspaces WHERE id = ?1", params![w], |_| Ok(()))
                    .optional()
                    .ok()
                    .flatten()
                    .is_some()
            })
            .unwrap_or_else(|| core.workspace.clone());
        let norm = normalize_url(&resolved);

        if !opts.force_new {
            let found: Option<String> = core
                .db
                .query_row(
                    "SELECT id FROM nodes WHERE workspace_id = ?1 AND profile = 'default' AND norm_url = ?2 LIMIT 1",
                    params![ws, norm],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            if let Some(fid) = found {
                existing = Some(fid);
                target_id = String::new();
            } else {
                target_id = insert_node_locked(&mut core, &ws, &resolved, &norm, &opts, now)?;
            }
        } else {
            target_id = insert_node_locked(&mut core, &ws, &resolved, &norm, &opts, now)?;
        }
    }

    if let Some(fid) = existing {
        // Existing node: restore if archived, then activate.
        {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            let stt: Option<String> = core
                .db
                .query_row("SELECT state FROM nodes WHERE id = ?1", params![fid], |r| r.get(0))
                .optional()
                .ok()
                .flatten();
            drop(core);
            if stt.as_deref() == Some("archived") {
                let st = shell.state();
                let core = st.0.lock().unwrap();
                restore_archived_locked(&core, &fid)?;
            }
        }
        activate_tab_internal(shell, &fid)?;
        return Ok(snapshot_now(shell));
    }

    activate_tab_internal(shell, &target_id)?;
    Ok(snapshot_now(shell))
}

/// Open a URL in the incognito session. Dedupe is scoped to the session: the
/// same URL in a normal workspace is a different tab and is never reused.
fn open_incognito_url_internal(
    shell: &Shell,
    resolved: &str,
    opts: &OpenOpts,
) -> Result<Snapshot, String> {
    let now = now_ms();
    let target_id = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.ensure_incognito();
        if !core.in_incognito() {
            core.prev_workspace = Some(core.workspace.clone());
        }
        let norm = normalize_url(resolved);
        let existing = if opts.force_new {
            None
        } else {
            core.find_incognito_by_norm(&norm)
        };
        match existing {
            Some(id) => id,
            None => {
                let parent_id = opts
                    .parent_id
                    .clone()
                    .filter(|pid| core.is_incognito_tab(pid));
                let id = new_id("p");
                core.tabs
                    .insert(id.clone(), Runtime::incognito(resolved, parent_id, now));
                id
            }
        }
    };
    activate_tab_internal(shell, &target_id)?;
    Ok(snapshot_now(shell))
}

/// Enter the incognito workspace, starting the session if needed. With a URL,
/// open it there; otherwise land on the session's active tab or its start
/// page. The persisted active workspace is left pointing at the last normal
/// workspace, so a restart never restores into incognito.
pub fn enter_incognito_internal(shell: &Shell, url: Option<&str>) -> Result<Snapshot, String> {
    if let Some(url) = url {
        let resolved = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            let engine = get_setting(&core.db, "search_engine").unwrap_or_else(|| "bing".into());
            resolve_input(url, &engine).ok_or_else(|| "地址为空".to_string())?
        };
        return open_incognito_url_internal(
            shell,
            &resolved,
            &OpenOpts {
                incognito: true,
                force_new: true,
                ..Default::default()
            },
        );
    }
    let (fresh, active) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let fresh = core.incognito.is_none();
        core.ensure_incognito();
        if !core.in_incognito() {
            core.prev_workspace = Some(core.workspace.clone());
            core.workspace = INCOGNITO_WS.to_string();
        }
        let active = core.active.get(INCOGNITO_WS).cloned().flatten();
        (fresh, active)
    };
    hide_all_webviews(shell);
    match active {
        Some(tid) => {
            let valid = {
                let st = shell.state();
                let core = st.0.lock().unwrap();
                core.is_incognito_tab(&tid)
            };
            if valid {
                activate_tab_internal(shell, &tid)?;
            } else {
                emit_state(shell);
                focus_shell(shell);
            }
        }
        None => {
            emit_state(shell);
            focus_shell(shell);
        }
    }
    if fresh {
        emit_toast(
            shell,
            "info",
            "已进入无痕工作区",
            "不记历史、不留登录态；\n网站与网络仍可见。",
        );
    }
    Ok(snapshot_now(shell))
}

/// Close the whole incognito session: every incognito webview is destroyed,
/// session downloads/permissions are dropped, the shared data store is
/// released, and the user returns to the previous normal workspace.
pub fn close_incognito_internal(shell: &Shell) -> Result<Snapshot, String> {
    let (labels, back_ws, was_in_incognito, cancelled_perms) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let was_in_incognito = core.in_incognito();
        let ids = core.incognito_tab_ids();
        for id in &ids {
            core.remember_closed_incognito_tab(id);
        }
        let mut labels = Vec::new();
        for id in &ids {
            if let Some(rt) = core.tabs.remove(id) {
                if let Some(l) = rt.label {
                    core.label_map.remove(&l);
                    labels.push(l);
                }
            }
        }
        let cancelled_perms = core.forget_tab_ephemera(&ids, &labels);
        core.incognito = None;
        core.active.remove(INCOGNITO_WS);
        let back = core
            .prev_workspace
            .take()
            .filter(|w| {
                core.db
                    .query_row("SELECT 1 FROM workspaces WHERE id = ?1", params![w], |_| Ok(()))
                    .optional()
                    .ok()
                    .flatten()
                    .is_some()
            })
            .or_else(|| {
                core.db
                    .query_row(
                        "SELECT id FROM workspaces ORDER BY sort ASC, created_at ASC LIMIT 1",
                        [],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()
                    .ok()
                    .flatten()
            });
        if was_in_incognito {
            if let Some(ws) = &back {
                core.workspace = ws.clone();
                let _ = set_setting(&core.db, "active_workspace", ws);
            }
        }
        (labels, back, was_in_incognito, cancelled_perms)
    };
    emit_permission_cancelled(shell, cancelled_perms);
    for l in labels {
        shell.close_webview(&l);
    }
    webview::drop_incognito_store(shell);
    if !was_in_incognito {
        // Closing a background session must not disturb the normal page
        // currently on screen.
        emit_state(shell);
        return Ok(snapshot_now(shell));
    }
    if let Some(ws) = back_ws {
        let target = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            if core.workspace == ws {
                core.active.get(&ws).cloned().flatten().filter(|tid| {
                    get_node(&core.db, tid)
                        .map(|n| n.workspace_id == ws && n.state != "archived")
                        .unwrap_or(false)
                })
            } else {
                None
            }
        };
        match target {
            Some(tid) => {
                if activate_tab_internal(shell, &tid).is_err() {
                    hide_all_webviews(shell);
                    emit_state(shell);
                    focus_shell(shell);
                }
            }
            None => {
                hide_all_webviews(shell);
                emit_state(shell);
                focus_shell(shell);
            }
        }
    } else {
        emit_state(shell);
    }
    Ok(snapshot_now(shell))
}

fn insert_node_locked(
    core: &mut Core,
    ws: &str,
    url: &str,
    norm: &str,
    opts: &OpenOpts,
    now: i64,
) -> Result<String, String> {
    // Resolve group + parent
    let mut parent_id: Option<String> = None;
    let mut group_id: Option<String> = None;
    if let Some(pid) = &opts.parent_id {
        if let Some(p) = get_node(&core.db, pid) {
            if &p.workspace_id == ws {
                group_id = Some(p.group_id.clone());
                parent_id = Some(p.id.clone());
            }
        }
    }
    if group_id.is_none() {
        if let Some(gid) = &opts.group_id {
            let ok: bool = core
                .db
                .query_row(
                    "SELECT 1 FROM groups WHERE id = ?1 AND workspace_id = ?2 AND kind != 'archive'",
                    params![gid, ws],
                    |_| Ok(()),
                )
                .optional()
                .ok()
                .flatten()
                .is_some();
            if ok {
                group_id = Some(gid.clone());
            }
        }
    }
    let gid = group_id
        .or_else(|| inbox_group_id(&core.db, ws))
        .ok_or_else(|| "找不到默认分组".to_string())?;

    let id = new_id("n");
    let title = domain_of(url);
    let seq = serde_json::to_string(&vec![url.to_string()]).unwrap_or_else(|_| "[]".into());
    core.db
        .execute(
            "INSERT INTO nodes (id, workspace_id, group_id, parent_id, url, norm_url, title, state, pinned, retained, zoom, profile, url_seq, url_idx, created_at, accessed_at, scroll_y, visit_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'cold', 0, 0, 1.0, 'default', ?8, 0, ?9, ?9, 0, 1)",
            params![id, ws, gid, parent_id, url, norm, title, seq, now],
        )
        .map_err(|e| e.to_string())?;
    let row = get_node(&core.db, &id).ok_or_else(|| "节点写入失败".to_string())?;
    let mut rt = Runtime::from_node(&row);
    rt.script_opened = opts.script_opened;
    core.tabs.insert(id.clone(), rt);
    // New tab becomes active in its workspace; UI switches workspace if needed.
    core.workspace = ws.to_string();
    let _ = set_setting(&core.db, "active_workspace", ws);
    Ok(id)
}

pub fn activate_tab_internal(shell: &Shell, id: &str) -> Result<(), String> {
    let now = now_ms();
    let (url, zoom, ws, need_create, label, incognito) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core.is_incognito_tab(id) {
            let rt = core.tabs.get_mut(id).unwrap();
            rt.accessed_at = now;
            let url = rt.current_url.clone();
            let zoom = rt.zoom;
            if rt.label.is_none() {
                rt.restore += 1;
                let lbl = format!(
                    "qz_{}_{}",
                    id.replace(|c: char| !c.is_ascii_alphanumeric(), ""),
                    rt.restore
                );
                (url, zoom, INCOGNITO_WS.to_string(), true, lbl, true)
            } else {
                let lbl = rt.label.clone().unwrap();
                (url, zoom, INCOGNITO_WS.to_string(), false, lbl, true)
            }
        } else {
            let node = get_node(&core.db, id).ok_or_else(|| "标签不存在".to_string())?;
            if node.kind == "folder" {
                return Err("书签目录不是标签，不能打开".into());
            }
            if node.state == "archived" {
                return Err("该标签已归档".into());
            }
            let ws = node.workspace_id.clone();
            let rt = core
                .tabs
                .entry(id.to_string())
                .or_insert_with(|| Runtime::from_node(&node));
            if rt.label.is_none() {
                rt.restore += 1;
                let lbl = format!(
                    "qz_{}_{}",
                    id.replace(|c: char| !c.is_ascii_alphanumeric(), ""),
                    rt.restore
                );
                (node.url.clone(), node.zoom, ws, true, lbl, false)
            } else {
                (node.url.clone(), node.zoom, ws, false, rt.label.clone().unwrap(), false)
            }
        }
    };

    if need_create {
        // Bound the loaded count before creating, not on the next GC tick:
        // rapid cold restores otherwise overshoot the cap (and the memory
        // peak) until reclamation catches up.
        gc::enforce_cap_before_activation(shell, id);
        if let Err(e) = create_webview(shell, id, &url, &label, zoom, false) {
            // roll back runtime label state
            let st = shell.state();
            let mut core = st.0.lock().unwrap();
            if let Some(rt) = core.tabs.get_mut(id) {
                rt.label = None;
            }
            return Err(e);
        }
    }

    let (others, overlay, sidebar_w, ui_zoom, page_scale, loading) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let mut loading = false;
        if let Some(rt) = core.tabs.get_mut(id) {
            let was_live = rt.state == "live";
            rt.label = Some(label.clone());
            rt.state = "live".into();
            rt.hidden_since = None;
            if need_create {
                rt.loading = true;
                rt.revealed = false;
                // Capture state is probed from the new document; the previous
                // one's device stream died with the old webview.
                rt.capture = false;
            } else if !rt.revealed {
                // Existing webview (hover-preloaded): the user opened the tab,
                // so it no longer counts as 预载 even if the first document is
                // still loading; show it right away like any loaded tab.
                rt.revealed = true;
            }
            if !was_live {
                // Cold/archived restore (and a hover-preloaded tab) gets the
                // same GC grace window, so it is not reaped right after the
                // user finally opened it.
                rt.restored_at = now;
            }
            // Show right away unless we are waiting for the first document of
            // a fresh webview; the shell skeleton covers that window.
            loading = !rt.revealed && rt.loading;
            if !loading {
                rt.revealed = true;
            }
        }
        core.label_map.insert(label.clone(), id.to_string());
        core.active.insert(ws.clone(), Some(id.to_string()));
        if incognito {
            // Never persist the incognito workspace as the restore target.
            if !core.in_incognito() {
                core.prev_workspace = Some(core.workspace.clone());
            }
            core.workspace = INCOGNITO_WS.to_string();
        } else {
            if core.in_incognito() {
                core.prev_workspace = Some(ws.clone());
            }
            core.workspace = ws.clone();
            let _ = set_setting(&core.db, "active_workspace", &ws);
            let _ = set_setting(&core.db, "last_active", &format!("{}|{}", ws, id));
            let _ = core.db.execute(
                "UPDATE nodes SET state = 'live', accessed_at = ?1, archived_at = NULL, visit_count = visit_count + ?2 WHERE id = ?3",
                params![now, if need_create { 1 } else { 0 }, id],
            );
        }
        let mut others = Vec::new();
        for (k, v) in core.tabs.iter_mut() {
            if k != id {
                if let Some(l) = &v.label {
                    others.push(l.clone());
                    if v.hidden_since.is_none() {
                        v.hidden_since = Some(now);
                    }
                }
            }
        }
        (
            others,
            core.overlay,
            core.sidebar_w,
            core.ui_zoom,
            page_scale_of(&core),
            loading,
        )
    };

    let (bx, by, bw, bh) = bounds_for(shell, sidebar_w, ui_zoom);
    let eff = effective_page_zoom(zoom, page_scale);
    let show_label = label.clone();
    let thaw_label = label.clone();
    let dev_shell = shell.clone();
    shell.run_on_main(move |ms| {
        for l in &others {
            // Close the previous tab's inspector (docked DevTools panel on
            // Windows; WKInspector on macOS) instead of leaving it attached
            // to a hidden webview.
            crate::shell::devtools::close(&dev_shell, ms, l);
            if let Some(wv) = ms.webviews.get(l) {
                crate::shell::webview::set_page_visible(wv, false);
            }
        }
        if !overlay {
            crate::shell::webview::set_page_bounds_in(ms, &show_label, bx, by, bw, bh);
            if let Some(wv) = ms.webviews.get(&show_label) {
                let _ = wv.zoom(eff);
                // A page that has not painted yet stays hidden so the shell's
                // skeleton shows instead of a white rectangle; `reveal_tab`
                // turns it visible from the load-finished hook.
                if !loading {
                    crate::shell::webview::set_page_visible(wv, true);
                    let _ = wv.focus();
                }
            }
        }
    });
    // Thaw a warm (suspended) tab before it receives input.
    shell.set_frozen(&thaw_label, false);
    if loading {
        spawn_reveal_fallback(shell, id);
    }
    emit_state(shell);
    Ok(())
}

/// Safety net for the skeleton: engines do not always deliver a finished-load
/// event (aborted navigations, network failures, engines eating the callback).
/// A permanently hidden page would look like a broken tab, so reveal whatever
/// has painted after `REVEAL_FALLBACK_MS`.
const REVEAL_FALLBACK_MS: u64 = 2000;

fn spawn_reveal_fallback(shell: &Shell, id: &str) {
    let shell = shell.clone();
    let id = id.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(REVEAL_FALLBACK_MS));
        reveal_tab(&shell, &id);
    });
}

/// Show an active tab's page webview once its first document is ready.
///
/// Cold restores and hover-preloaded tabs are created hidden (the shell draws
/// a skeleton meanwhile). Idempotent: called from `on_load_finished` and from
/// the fallback timer. Nothing happens when the tab is no longer active or a
/// sheet is open (the sheet already hides page webviews).
fn reveal_tab(shell: &Shell, id: &str) {
    let (label, zoom, page_scale, sidebar_w, ui_zoom, show) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let show = core.active_id().as_deref() == Some(id) && !core.overlay;
        if show {
            if let Some(rt) = core.tabs.get_mut(id) {
                rt.revealed = true;
            }
        }
        let label = core.tabs.get(id).and_then(|r| r.label.clone());
        (
            label,
            core.tab_zoom(id),
            page_scale_of(&core),
            core.sidebar_w,
            core.ui_zoom,
            show,
        )
    };
    let Some(label) = label else { return };
    if !show {
        return;
    }
    let (bx, by, bw, bh) = bounds_for(shell, sidebar_w, ui_zoom);
    let eff = effective_page_zoom(zoom, page_scale);
    shell.run_on_main(move |ms| {
        crate::shell::webview::set_page_bounds_in(ms, &label, bx, by, bw, bh);
        if let Some(wv) = ms.webviews.get(&label) {
            let _ = wv.zoom(eff);
            crate::shell::webview::set_page_visible(wv, true);
            let _ = wv.focus();
        }
    });
}

/// Hover preload: build a cold tab's page webview in the background (hidden)
/// so clicking the row only has to reveal an already-loading page.
///
/// Bounded by `loaded_cap`: a preloaded tab counts as loaded (state `warm`), so
/// the same GC sweep that reaps warm tabs can take it back. Persisted state is
/// untouched — the node row stays `cold` until the user actually opens the tab.
/// Archived tabs are skipped: opening one has to move it out of the archive
/// group first, so there is nothing useful to preload.
pub fn preload_tab(shell: &Shell, id: &str) -> Result<bool, String> {
    let now = now_ms();
    let (url, zoom, label) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.tabs.get(id).is_some_and(|rt| rt.label.is_some()) {
            return Ok(false);
        }
        let loaded = core.tabs.values().filter(|rt| rt.label.is_some()).count();
        if loaded >= load_settings(&core.db).loaded_cap as usize {
            return Ok(false);
        }
        let (url, zoom) = if core.is_incognito_tab(id) {
            let rt = core.tabs.get(id).ok_or_else(|| "标签不存在".to_string())?;
            if rt.state != "cold" {
                return Ok(false);
            }
            (rt.current_url.clone(), rt.zoom)
        } else {
            let node = get_node(&core.db, id).ok_or_else(|| "标签不存在".to_string())?;
            if node.kind == "folder" || node.state != "cold" {
                return Ok(false);
            }
            (node.url.clone(), node.zoom)
        };
        let restore = core.tabs.get(id).map(|rt| rt.restore).unwrap_or(0) + 1;
        let label = format!(
            "qz_{}_{}",
            id.replace(|c: char| !c.is_ascii_alphanumeric(), ""),
            restore
        );
        (url, zoom, label)
    };
    create_webview(shell, id, &url, &label, zoom, false)?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core.tabs.get(id).is_some_and(|rt| rt.label.is_some()) {
            // Lost the race against a real activation: drop the extra webview
            // instead of leaving an unreferenced one alive.
            let orphan = label.clone();
            drop(core);
            shell.run_on_main(move |ms| {
                #[cfg(target_os = "windows")]
                webview::forget_windows_guard(&orphan);
                ms.webviews.remove(&orphan);
            });
            return Ok(false);
        }
        if !core.tabs.contains_key(id) {
            let Some(row) = get_node(&core.db, id) else {
                return Ok(false);
            };
            core.tabs.insert(id.to_string(), Runtime::from_node(&row));
        }
        if let Some(rt) = core.tabs.get_mut(id) {
            rt.restore += 1;
            rt.label = Some(label.clone());
            // A preloaded tab holds a renderer / process, so it counts as
            // loaded even though its node row still reads `cold`. Only
            // platforms with a real warm-freeze tier may call it warm;
            // elsewhere it is just a hidden live webview (macOS/Linux skip
            // the warm tier entirely).
            rt.state = if crate::gc::WARM_FREEZE_SUPPORTED {
                "warm"
            } else {
                "live"
            }
            .into();
            rt.hidden_since = Some(now);
            rt.loading = true;
            rt.revealed = false;
            rt.restored_at = 0;
        }
        core.label_map.insert(label, id.to_string());
    }
    spawn_reveal_fallback(shell, id);
    Ok(true)
}

/// Agent 新建标签的落点分组名：多标签任务打开的页面统一落在当前工作区的
/// 「AI 任务」组，任务结束后保留供用户审阅（近似沙盒落点，不单独建工作区）。
pub const AGENT_GROUP_NAME: &str = "AI 任务";

/// 取（必要时创建）当前工作区的「AI 任务」分组；无痕工作区没有分组，返回 None。
pub fn agent_group_id(shell: &Shell) -> Option<String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let ws = core.workspace.clone();
    if ws == INCOGNITO_WS {
        return None;
    }
    let found: Option<String> = core
        .db
        .query_row(
            "SELECT id FROM groups WHERE workspace_id = ?1 AND name = ?2 AND kind = 'custom' LIMIT 1",
            params![ws, AGENT_GROUP_NAME],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if found.is_some() {
        return found;
    }
    let sort: i64 = core
        .db
        .query_row(
            "SELECT COALESCE(MAX(sort), 0) + 1 FROM groups WHERE workspace_id = ?1 AND kind = 'custom'",
            params![ws],
            |r| r.get(0),
        )
        .unwrap_or(1);
    let id = new_id("g");
    core.db
        .execute(
            "INSERT INTO groups (id, workspace_id, name, kind, sort, collapsed, created_at) \
             VALUES (?1, ?2, ?3, 'custom', ?4, 0, ?5)",
            params![id, ws, AGENT_GROUP_NAME, sort.clamp(1, 900), now_ms()],
        )
        .ok()?;
    Some(id)
}

/// 任务代理开标签：节点落在指定分组（默认「AI 任务」组）并隐藏预加载。
/// 是否切到前台由任务层决定——它先把新标签登记进任务标签清单（`agent-tabs`），
/// 再 `activate_tab_internal`，这样外壳面板能跟着任务走而不会被标签切换冲掉。
pub fn open_task_url(
    shell: &Shell,
    raw: &str,
    group_id: Option<String>,
) -> Result<String, String> {
    let resolved = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let engine = get_setting(&core.db, "search_engine").unwrap_or_else(|| "bing".into());
        resolve_input(raw, &engine).ok_or_else(|| "地址为空".to_string())?
    };
    let id = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core.in_incognito() {
            return Err("无痕工作区不支持后台开标签".into());
        }
        let ws = core.workspace.clone();
        let norm = normalize_url(&resolved);
        let found: Option<String> = core
            .db
            .query_row(
                "SELECT id FROM nodes WHERE workspace_id = ?1 AND profile = 'default' AND norm_url = ?2 \
                 AND state != 'archived' AND kind != 'folder' LIMIT 1",
                params![ws, norm],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        match found {
            Some(fid) => fid,
            None => {
                let opts = OpenOpts {
                    group_id,
                    force_new: true,
                    force_normal: true,
                    ..Default::default()
                };
                insert_node_locked(&mut core, &ws, &resolved, &norm, &opts, now_ms())?
            }
        }
    };
    let _ = preload_tab(shell, &id);
    emit_state(shell);
    Ok(id)
}

pub fn new_tab_internal(shell: &Shell) -> Result<Snapshot, String> {
    let now = now_ms();
    let (hide, ws) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let ws = core.workspace.clone();
        let prev = core.active.get(&ws).cloned().flatten();
        let mut hide = None;
        if let Some(pid) = prev {
            if let Some(rt) = core.tabs.get_mut(&pid) {
                hide = rt.label.clone();
                if rt.hidden_since.is_none() {
                    rt.hidden_since = Some(now);
                }
            }
        }
        core.active.insert(ws.clone(), None);
        if ws != INCOGNITO_WS {
            let _ = set_setting(&core.db, "last_active", &format!("{}|", ws));
        }
        (hide, ws)
    };
    let _ = ws;
    if let Some(l) = hide {
        let dev_shell = shell.clone();
        shell.run_on_main(move |ms| {
            crate::shell::devtools::close(&dev_shell, ms, &l);
            if let Some(wv) = ms.webviews.get(&l) {
                crate::shell::webview::set_page_visible(wv, false);
            }
        });
    }
    // The empty start page has no child webview; focus the shell so keyboard
    // shortcuts (Ctrl+1..9, Ctrl+W, ...) and text input keep working.
    focus_shell(shell);
    emit_state(shell);
    Ok(snapshot_now(shell))
}

/// Put keyboard focus on the shell UI webview (used when no page webview is
/// visible, e.g. the empty start page after Ctrl+T / closing the last tab).
pub fn focus_shell(shell: &Shell) {
    shell.focus("main");
}

pub fn close_tab_internal(shell: &Shell, id: &str, permanent: bool) -> Result<(), String> {
    // Incognito tabs close without a trace: no closed_tabs row, no history
    // backfill, nothing to reopen. Closing the last one ends the session.
    let is_incognito = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.is_incognito_tab(id)
    };
    if is_incognito {
        let (label, next, last, cancelled_perms) = {
            let st = shell.state();
            let mut core = st.0.lock().unwrap();
            core.remember_closed_incognito_tab(id);
            let was_active =
                core.active.get(INCOGNITO_WS).cloned().flatten().as_deref() == Some(id);
            let label = core.tabs.remove(id).and_then(|rt| rt.label).map(|l| {
                core.label_map.remove(&l);
                l
            });
            // Children keep their place in the session tree.
            for rt in core.tabs.values_mut() {
                if rt.parent_id.as_deref() == Some(id) {
                    rt.parent_id = None;
                }
            }
            let remaining = core.incognito_tab_ids();
            let last = remaining.is_empty();
            let mut next = None;
            if was_active && !last {
                next = remaining
                    .iter()
                    .max_by_key(|tid| {
                        core.tabs.get(*tid).map(|rt| rt.accessed_at).unwrap_or(0)
                    })
                    .cloned();
                core.active.insert(INCOGNITO_WS.to_string(), next.clone());
            }
            let labels: Vec<String> = label.iter().cloned().collect();
            let cancelled_perms =
                core.forget_tab_ephemera(&[id.to_string()], &labels);
            (label, next, last, cancelled_perms)
        };
        emit_permission_cancelled(shell, cancelled_perms);
        if let Some(l) = label {
            shell.close_webview(&l);
        }
        if last {
            close_incognito_internal(shell)?;
        } else if let Some(nid) = next {
            // Only follow to the next incognito tab when the user is
            // actually in the incognito workspace; closing a background
            // tab must not yank them out of a normal page.
            let in_incognito = {
                let st = shell.state();
                let core = st.0.lock().unwrap();
                core.in_incognito()
            };
            if in_incognito {
                activate_tab_internal(shell, &nid)?;
            } else {
                emit_state(shell);
            }
        } else {
            emit_state(shell);
        }
        return Ok(());
    }
    let now = now_ms();
    let (close_label, next_id, navigate, cancelled_perms) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let Some(node) = get_node(&core.db, id) else {
            return Ok(());
        };
        // 书签目录节点：删除整棵子树（目录内都是归档书签，没有正在运行的 webview）。
        if node.kind == "folder" {
            let _ = core.db.execute(
                "WITH RECURSIVE sub(id) AS (
                     SELECT id FROM nodes WHERE id = ?1
                     UNION ALL
                     SELECT n.id FROM nodes n JOIN sub s ON n.parent_id = s.id
                 )
                 DELETE FROM nodes WHERE id IN (SELECT id FROM sub)",
                params![id],
            );
            drop(core);
            emit_state(shell);
            return Ok(());
        }
        let navigate = core.workspace == node.workspace_id;
        let ws = node.workspace_id.clone();
        let label = core.tabs.get(id).and_then(|r| r.label.clone());
        // Archived nodes are already closed; closing them via x removes the entry from the tree
        // (retained flag must not send them back into archive again).
        let keep = !permanent && node.state != "archived" && (node.pinned || node.retained);
        if !permanent && !keep && !node.url.is_empty() {
            let _ = core.db.execute(
                "INSERT INTO closed_tabs (url, title, workspace_id, group_id, zoom, closed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    node.url,
                    node.title,
                    node.workspace_id,
                    node.group_id,
                    node.zoom,
                    now
                ],
            );
            let _ = core.db.execute(
                "DELETE FROM closed_tabs WHERE id NOT IN (SELECT id FROM closed_tabs ORDER BY closed_at DESC LIMIT 50)",
                [],
            );
        }
        if keep {
            // 收藏（retained）关闭后回到「收藏」分组；只有固定标签才进「已归档」。
            let target = if node.retained {
                bookmarks_group_id(&core.db, &ws).or_else(|| archive_group_id(&core.db, &ws))
            } else {
                archive_group_id(&core.db, &ws)
            }
            .unwrap_or_else(|| node.group_id.clone());
            let _ = core.db.execute(
                "UPDATE nodes SET state = 'archived', archived_at = ?1, pinned = 0, group_id = ?2, parent_id = NULL WHERE id = ?3",
                params![now, target, id],
            );
            let _ = core.db.execute(
                "UPDATE nodes SET parent_id = NULL WHERE parent_id = ?1",
                params![id],
            );
        } else {
            // 彻底删除（permanent）不进历史；普通关闭/移除归档节点进历史，可搜索找回。
            if !permanent {
                record_history(&core.db, &node.url, &node.title, now);
            }
            let _ = core.db.execute(
                "UPDATE nodes SET parent_id = ?1 WHERE parent_id = ?2",
                params![node.parent_id, id],
            );
            let _ = core.db.execute("DELETE FROM nodes WHERE id = ?1", params![id]);
        }
        core.tabs.remove(id);
        core.vault.candidates.remove(id);
        core.vault.pending_saves.retain(|_, p| p.tab_id != id);
        if let Some(l) = &label {
            core.label_map.remove(l);
        }
        let was_active = core.active.get(&ws).cloned().flatten().as_deref() == Some(id);
        let mut next = None;
        if was_active {
            let nxt: Option<String> = core
                .db
                .query_row(
                    "SELECT id FROM nodes WHERE workspace_id = ?1 AND state != 'archived' ORDER BY accessed_at DESC LIMIT 1",
                    params![ws],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            core.active.insert(ws.clone(), nxt.clone());
            let _ = set_setting(
                &core.db,
                "last_active",
                &format!("{}|{}", ws, nxt.clone().unwrap_or_default()),
            );
            next = nxt;
        }
        let labels: Vec<String> = label.iter().cloned().collect();
        let cancelled_perms = core.forget_tab_ephemera(&[id.to_string()], &labels);
        (label, next, navigate, cancelled_perms)
    };
    emit_permission_cancelled(shell, cancelled_perms);

    if let Some(l) = close_label {
        shell.close_webview(&l);
    }
    match next_id {
        Some(nid) if navigate => activate_tab_internal(shell, &nid)?,
        _ => {
            if navigate {
                focus_shell(shell);
            }
            emit_state(shell);
        }
    }
    Ok(())
}

struct ClosedRow {
    id: i64,
    url: String,
    workspace_id: String,
    group_id: Option<String>,
    zoom: f64,
}

fn closed_row(shell: &Shell, id: Option<i64>) -> Option<ClosedRow> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let sql = match id {
        Some(_) => "SELECT id, url, workspace_id, group_id, zoom FROM closed_tabs WHERE id = ?1",
        None => "SELECT id, url, workspace_id, group_id, zoom FROM closed_tabs ORDER BY closed_at DESC LIMIT 1",
    };
    let mut stmt = core.db.prepare(sql).ok()?;
    let map = |r: &rusqlite::Row<'_>| {
        Ok(ClosedRow {
            id: r.get(0)?,
            url: r.get(1)?,
            workspace_id: r.get(2)?,
            group_id: r.get(3)?,
            zoom: r.get(4)?,
        })
    };
    match id {
        Some(id) => stmt.query_row(params![id], map).optional().ok().flatten(),
        None => stmt.query_row([], map).optional().ok().flatten(),
    }
}

fn restore_closed_row(shell: &Shell, row: ClosedRow) -> Result<Snapshot, String> {
    let snap = open_url_internal(
        shell,
        &row.url,
        OpenOpts {
            parent_id: None,
            force_new: true,
            group_id: row.group_id,
            workspace_id: Some(row.workspace_id),
            incognito: false,
            force_normal: true,
            script_opened: false,
        },
    )?;
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let _ = core
            .db
            .execute("DELETE FROM closed_tabs WHERE id = ?1", params![row.id]);
    }
    if let Some(active) = snap.active_tab.as_deref() {
        if (row.zoom - 1.0).abs() > 0.001 {
            let _ = zoom_internal(shell, active, row.zoom);
        }
    }
    Ok(snapshot_now(shell))
}

pub fn reopen_closed_internal(shell: &Shell) -> Result<(), String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.in_incognito() {
            drop(core);
            emit_toast(shell, "info", "无痕模式不恢复标签", "无痕标签关闭后不留记录，无法重新打开。");
            return Ok(());
        }
    }
    let Some(row) = closed_row(shell, None) else {
        emit_toast(shell, "info", "没有可重新打开的标签页", "关闭标签页后可以在这里找回。");
        return Ok(());
    };
    restore_closed_row(shell, row)?;
    Ok(())
}

pub fn restore_closed(shell: &Shell, id: i64) -> Result<Snapshot, String> {
    let row = closed_row(shell, Some(id)).ok_or_else(|| "该记录已不存在".to_string())?;
    restore_closed_row(shell, row)
}

pub fn make_cold(shell: &Shell, id: &str) -> bool {
    let (label, cancelled_perms) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        // Windows: destroying the last InPrivate controller releases the
        // profile and would silently end the session's login state while
        // the workspace still looks open. Keep one webview warm instead.
        if cfg!(target_os = "windows") && core.is_last_loaded_incognito(id) {
            return false;
        }
        let Some(rt) = core.tabs.get_mut(id) else {
            return false;
        };
        let Some(label) = rt.label.take() else {
            return false;
        };
        rt.state = "cold".into();
        rt.hidden_since = None;
        rt.loading = false;
        let seq = serde_json::to_string(&rt.url_seq).unwrap_or_else(|_| "[]".into());
        let idx = rt.url_idx as i64;
        let url = rt.current_url.clone();
        let scroll = rt.scroll_y;
        core.label_map.remove(&label);
        if !core.is_incognito_tab(id) {
            let _ = core.db.execute(
                "UPDATE nodes SET state = 'cold', url = ?1, norm_url = ?2, url_seq = ?3, url_idx = ?4, scroll_y = ?5 WHERE id = ?6",
                params![url, normalize_url(&url), seq, idx, scroll, id],
            );
        }
        let cancelled_perms =
            core.forget_tab_ephemera(&[id.to_string()], std::slice::from_ref(&label));
        (label, cancelled_perms)
    };
    emit_permission_cancelled(shell, cancelled_perms);
    shell.close_webview(&label);
    emit_state(shell);
    true
}

pub fn navigate_tab_internal(shell: &Shell, id: &str, url: &str) -> Result<(), String> {
    let parsed: url::Url = url.parse().map_err(|e| format!("无效地址: {e}"))?;
    let label = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs.get(id).and_then(|r| r.label.clone())
    };
    if let Some(label) = label {
        // A suspended (warm) webview must be resumed before navigating it.
        shell.set_frozen(&label, false);
        let url_s = parsed.to_string();
        if let Some(res) = shell
            .with_webview_sync(&label, move |wv| wv.load_url(&url_s).map_err(|e| e.to_string()))
        {
            res?;
            shell.focus(&label);
            return Ok(());
        }
    }
    // Cold / missing webview: update descriptor and activate (will load the new url)
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if !core.is_incognito_tab(id) {
            let seq = serde_json::to_string(&vec![url.to_string()]).unwrap_or_else(|_| "[]".into());
            let _ = core.db.execute(
                "UPDATE nodes SET url = ?1, norm_url = ?2, url_seq = ?3, url_idx = 0, state = 'cold' WHERE id = ?4",
                params![url, normalize_url(url), seq, id],
            );
        }
        if let Some(rt) = core.tabs.get_mut(id) {
            rt.current_url = url.to_string();
            rt.url_seq = vec![url.to_string()];
            rt.url_idx = 0;
        } else if let Some(node) = get_node(&core.db, id) {
            let mut rt = Runtime::from_node(&node);
            rt.current_url = url.to_string();
            rt.url_seq = vec![url.to_string()];
            rt.url_idx = 0;
            core.tabs.insert(id.to_string(), rt);
        }
    }
    activate_tab_internal(shell, id)
}

pub fn navigate_active_internal(shell: &Shell, input: &str) -> Result<Snapshot, String> {
    let resolved = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let engine = get_setting(&core.db, "search_engine").unwrap_or_else(|| "bing".into());
        resolve_input(input, &engine).ok_or_else(|| "地址为空".to_string())?
    };
    let active = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.active_id()
    };
    match active {
        Some(id) => {
            navigate_tab_internal(shell, &id, &resolved)?;
            Ok(snapshot_now(shell))
        }
        None => open_url_internal(
            shell,
            &resolved,
            OpenOpts {
                parent_id: None,
                force_new: false,
                group_id: None,
                workspace_id: None,
                incognito: false,
                force_normal: false,
                script_opened: false,
            },
        ),
    }
}

pub fn go_back_internal(shell: &Shell, id: &str) -> Result<(), String> {
    let plan = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let Some(rt) = core.tabs.get_mut(id) else {
            return Ok(());
        };
        if rt.url_idx == 0 {
            return Ok(());
        }
        rt.url_idx -= 1;
        let target = rt.url_seq.get(rt.url_idx).cloned().unwrap_or_default();
        rt.suppress_push_until = now_ms() + 1500;
        let label = rt.label.clone();
        let idx_now = rt.url_idx as i64;
        if label.is_none() {
            if !core.is_incognito_tab(id) {
                let _ = core.db.execute(
                    "UPDATE nodes SET url = ?1, norm_url = ?2, url_idx = ?3 WHERE id = ?4",
                    params![target, normalize_url(&target), idx_now, id],
                );
            }
            if let Some(r) = core.tabs.get_mut(id) {
                r.current_url = target.clone();
            }
        }
        (label, target)
    };
    if let Some(label) = plan.0 {
        shell.eval(&label, "history.back()");
        emit_state(shell);
    } else {
        activate_tab_internal(shell, id)?;
    }
    Ok(())
}

pub fn go_forward_internal(shell: &Shell, id: &str) -> Result<(), String> {
    let plan = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let Some(rt) = core.tabs.get_mut(id) else {
            return Ok(());
        };
        if rt.url_idx + 1 >= rt.url_seq.len() {
            return Ok(());
        }
        rt.url_idx += 1;
        let target = rt.url_seq.get(rt.url_idx).cloned().unwrap_or_default();
        rt.suppress_push_until = now_ms() + 1500;
        let label = rt.label.clone();
        let idx_now = rt.url_idx as i64;
        if label.is_none() {
            if !core.is_incognito_tab(id) {
                let _ = core.db.execute(
                    "UPDATE nodes SET url = ?1, norm_url = ?2, url_idx = ?3 WHERE id = ?4",
                    params![target, normalize_url(&target), idx_now, id],
                );
            }
            if let Some(r) = core.tabs.get_mut(id) {
                r.current_url = target.clone();
            }
        }
        (label, target)
    };
    if let Some(label) = plan.0 {
        shell.eval(&label, "history.forward()");
        emit_state(shell);
    } else {
        activate_tab_internal(shell, id)?;
    }
    Ok(())
}

pub fn reload_internal(shell: &Shell, id: &str) -> Result<(), String> {
    let label = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs.get(id).and_then(|r| r.label.clone())
    };
    if let Some(label) = label {
        if let Some(res) = shell.with_webview_sync(&label, |wv| wv.reload().map_err(|e| e.to_string())) {
            res?;
        }
        Ok(())
    } else {
        activate_tab_internal(shell, id)
    }
}

/// Hard reload: revalidate through the network bypassing the web cache.
/// Uses WKWebView's `reloadFromOrigin` on macOS; falls back to a normal reload.
pub fn reload_hard_internal(shell: &Shell, id: &str) -> Result<(), String> {
    let label = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs.get(id).and_then(|r| r.label.clone())
    };
    if let Some(label) = label {
        #[cfg(target_os = "macos")]
        {
            use wry::WebViewExtMacOS;
            let done = shell
                .with_webview_sync(&label, |wv| unsafe {
                    let view = wv.webview();
                    let obj = &*view as *const _ as *mut objc2::runtime::AnyObject;
                    if obj.is_null() {
                        return false;
                    }
                    // reloadFromOrigin returns void; declaring a pointer
                    // return type here was undefined behaviour.
                    let _: () = objc2::msg_send![obj, reloadFromOrigin];
                    true
                })
                .unwrap_or(false);
            if done {
                return Ok(());
            }
        }
        if let Some(res) = shell.with_webview_sync(&label, |wv| wv.reload().map_err(|e| e.to_string())) {
            res?;
        }
        Ok(())
    } else {
        activate_tab_internal(shell, id)
    }
}

pub fn zoom_internal(shell: &Shell, id: &str, zoom: f64) -> Result<f64, String> {
    let zoom = ((zoom * 100.0).round() / 100.0).clamp(0.5, 2.5);
    let (label, page_scale) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core.is_incognito_tab(id) {
            if let Some(rt) = core.tabs.get_mut(id) {
                rt.zoom = zoom;
            }
        } else {
            let _ = core
                .db
                .execute("UPDATE nodes SET zoom = ?1 WHERE id = ?2", params![zoom, id]);
        }
        (
            core.tabs.get(id).and_then(|r| r.label.clone()),
            page_scale_of(&core),
        )
    };
    if let Some(label) = label {
        shell.set_zoom(&label, effective_page_zoom(zoom, page_scale));
    }
    // WebView2 (Windows page-shortcut path): page-focused zoom keys are
    // forwarded as `pinea-bridge://key` navigations that on_navigation cancels.
    // When the cancellation completes, WebView2 resets the current document's
    // zoom to 1.0 (WebView2Feedback#2349), swallowing the set_zoom above, and
    // no NavigationCompleted fires for a load cancelled at NavigationStarting,
    // so there is no completion event to hook. Re-apply the persisted zoom
    // after the cancellation has settled. The tiny nudge covers the variant
    // where the controller already reports the target factor and setting an
    // identical factor would be a no-op. macOS applies zoom through the NSEvent
    // monitor without any navigation and does not need this re-application.
    #[cfg(not(target_os = "macos"))]
    {
        let s = shell.clone();
        let tab_id = id.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let (label, zoom, page_scale) = {
                let st = s.state();
                let core = st.0.lock().unwrap();
                let label = core.tabs.get(&tab_id).and_then(|r| r.label.clone());
                let zoom = core.tab_zoom(&tab_id);
                (label, zoom, page_scale_of(&core))
            };
            if let Some(label) = label {
                let eff = effective_page_zoom(zoom, page_scale);
                s.zoom_twice(&label, zoom_nudge(eff), eff);
            }
        });
    }
    emit_state(shell);
    Ok(zoom)
}

/// Zoom the shell UI when there is no active tab. Without this, the zoom
/// shortcuts advertised on the start page are a no-op there. The user shell
/// zoom is multiplied by the font-size tier factor so both settings compose.
pub fn zoom_shell_internal(shell: &Shell, delta: f64) -> Result<f64, String> {
    let cur = SHELL_ZOOM.load(Ordering::Relaxed) as f64 / 100.0;
    let raw = if delta == 0.0 { 1.0 } else { cur + delta };
    let target = ((raw * 100.0).round() / 100.0).clamp(0.5, 2.5);
    SHELL_ZOOM.store((target * 100.0).round() as u64, Ordering::Relaxed);
    let zoom = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let font_size = load_settings(&core.db).font_size;
        let zoom = shell_effective_zoom(&font_size);
        let collapsed = core.sidebar_w <= 0.5;
        core.ui_zoom = zoom;
        if !collapsed {
            core.sidebar_w = SIDEBAR_W * zoom;
        }
        if core.ai_panel_w > 0.5 {
            core.ai_panel_w = core.ai_panel_base_w * zoom;
        }
        zoom
    };
    shell.set_zoom("main", zoom);
    apply_layout(shell);
    Ok(target)
}

pub fn zoom_shell(shell: &Shell, delta: f64) -> Result<f64, String> {
    zoom_shell_internal(shell, delta)
}

/// Called by the shell UI once its document is ready: applying the font-tier
/// zoom from the frontend avoids touching the WebView2 controller during the
/// native setup phase, where set_zoom can block before the controller exists.
pub fn sync_shell_zoom(shell: &Shell) -> Result<(), String> {
    apply_shell_zoom(shell);
    Ok(())
}

fn restore_archived_locked(core: &Core, id: &str) -> Result<(), String> {
    let Some(node) = get_node(&core.db, id) else {
        return Err("节点不存在".into());
    };
    if node.kind == "folder" {
        return Err("书签目录不能直接打开".into());
    }
    let inbox = inbox_group_id(&core.db, &node.workspace_id).ok_or("找不到默认分组")?;
    // 打开收藏即把它变回默认分组的活动标签；关闭时因 retained=1 自动回收藏。
    let now = now_ms();
    core.db
        .execute(
            "UPDATE nodes SET state = 'cold', group_id = ?1, archived_at = NULL, accessed_at = ?2 WHERE id = ?3",
            params![inbox, now, id],
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn restore_archived_internal(shell: &Shell, id: &str) -> Result<(), String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        restore_archived_locked(&core, id)?;
    }
    emit_state(shell);
    Ok(())
}

pub fn open_archived_internal(shell: &Shell, id: &str) -> Result<Snapshot, String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        restore_archived_locked(&core, id)?;
    }
    activate_tab_internal(shell, id)?;
    Ok(snapshot_now(shell))
}

// ---------------------------------------------------------------------------
// Overlay / layout
// ---------------------------------------------------------------------------

pub fn set_overlay_internal(shell: &Shell, open: bool) {
    let (label, zoom, sidebar_w, ui_zoom, page_scale) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.overlay = open;
        let id = core.active_id();
        let label = id.as_ref().and_then(|i| core.tabs.get(i).and_then(|r| r.label.clone()));
        let zoom = id.as_ref().map(|i| core.tab_zoom(i)).unwrap_or(1.0);
        (
            label,
            zoom,
            core.sidebar_w,
            core.ui_zoom,
            page_scale_of(&core),
        )
    };
    let Some(label) = label else {
        return;
    };
    let (bx, by, bw, bh) = bounds_for(shell, sidebar_w, ui_zoom);
    let eff = effective_page_zoom(zoom, page_scale);
    shell.run_on_main(move |ms| {
        if open {
            if let Some(wv) = ms.webviews.get(&label) {
                crate::shell::webview::set_page_visible(wv, false);
            }
            // macOS：页面容器的隐藏交给 `set_page_visible` 一起处理——只隐藏内部
            // WKWebView 会让外层容器（plain NSView）变成命中目标，把页区内的指针
            // 事件全部吃掉，外壳的浮层（标签面板、设置、地址栏补全）就收不到
            // mousemove，hover 与点击都失效。
            // 浮层期间同时保持 acceptsMouseMovedEvents，并把焦点交给外壳 webview。
            #[cfg(target_os = "macos")]
            unsafe {
                use tao::platform::macos::WindowExtMacOS;
                if let Some(win) = ms.window.as_ref() {
                    let ns_window = win.ns_window() as *mut objc2::runtime::AnyObject;
                    if !ns_window.is_null() {
                        let _: () = objc2::msg_send![
                            ns_window,
                            setAcceptsMouseMovedEvents: objc2::runtime::Bool::YES
                        ];
                    }
                }
                if let Some(ui) = ms.webviews.get("main") {
                    let _ = ui.focus();
                }
            }
        } else {
            crate::shell::webview::set_page_bounds_in(ms, &label, bx, by, bw, bh);
            if let Some(wv) = ms.webviews.get(&label) {
                // Re-apply zoom when the webview becomes visible again: a zoom
                // set while hidden may not have been painted.
                let _ = wv.zoom(eff);
                crate::shell::webview::set_page_visible(wv, true);
                let _ = wv.focus();
            }
        }
    });
}

pub fn apply_layout(shell: &Shell) {
    let (label, zoom, overlay, sidebar_w, ui_zoom, page_scale, was_fs) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let id = core.active_id();
        let label = id.as_ref().and_then(|i| core.tabs.get(i).and_then(|r| r.label.clone()));
        let zoom = id.as_ref().map(|i| core.tab_zoom(i)).unwrap_or(1.0);
        (
            label,
            zoom,
            core.overlay,
            core.sidebar_w,
            core.ui_zoom,
            page_scale_of(&core),
            core.fullscreen,
        )
    };
    let fs = shell.window_info().fullscreen;
    if fs != was_fs {
        {
            let st = shell.state();
            let mut core = st.0.lock().unwrap();
            core.fullscreen = fs;
        }
        shell.emit("fullscreen-changed", fs);
    }
    let Some(label) = label else {
        return;
    };
    let (bx, by, bw, bh) = bounds_for(shell, sidebar_w, ui_zoom);
    let eff = effective_page_zoom(zoom, page_scale);
    let layout_shell = shell.clone();
    shell.run_on_main(move |ms| {
        // Keep a docked DevTools panel anchored to the content area on every
        // layout pass (window resize, sidebar toggle, UI zoom).
        crate::shell::devtools::layout_with(&layout_shell, sidebar_w, ui_zoom);
        crate::shell::webview::set_page_bounds_in(ms, &label, bx, by, bw, bh);
        if let Some(wv) = ms.webviews.get(&label) {
            // Bounds changes must keep the tab's persisted zoom in sync.
            let _ = wv.zoom(eff);
            if overlay {
                crate::shell::webview::set_page_visible(wv, false);
            }
        }
    });
}

pub fn set_sidebar_internal(shell: &Shell, collapsed: bool) -> Result<(), String> {
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let sidebar_w = if collapsed { 0.0 } else { SIDEBAR_W * core.ui_zoom };
        core.sidebar_w = sidebar_w;
        let _ = set_setting(&core.db, "sidebar_collapsed", if collapsed { "1" } else { "0" });
    }
    apply_layout(shell);
    emit_state(shell);
    Ok(())
}

// ---------------------------------------------------------------------------
// Groups / workspaces / pinning
// ---------------------------------------------------------------------------

fn create_group_internal(shell: &Shell, workspace_id: &str, name: &str) -> Result<(), String> {
    if workspace_id == INCOGNITO_WS {
        return Err("无痕工作区不支持分组".into());
    }
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let sort: i64 = core
            .db
            .query_row(
                "SELECT COALESCE(MAX(sort), 0) + 1 FROM groups WHERE workspace_id = ?1 AND kind = 'custom'",
                params![workspace_id],
                |r| r.get(0),
            )
            .unwrap_or(1);
        let sort = sort.clamp(1, 900);
        core.db
            .execute(
                "INSERT INTO groups (id, workspace_id, name, kind, sort, collapsed, created_at) VALUES (?1, ?2, ?3, 'custom', ?4, 0, ?5)",
                params![new_id("g"), workspace_id, name, sort, now_ms()],
            )
            .map_err(|e| e.to_string())?;
    }
    emit_state(shell);
    Ok(())
}

fn delete_group_internal(shell: &Shell, group_id: &str) -> Result<(), String> {
    if group_id == INCOGNITO_GROUP {
        return Err("无痕分组不能删除，关闭无痕工作区即可销毁会话".into());
    }
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let row: Option<(String, String)> = core
            .db
            .query_row(
                "SELECT workspace_id, kind FROM groups WHERE id = ?1",
                params![group_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let Some((ws, kind)) = row else {
            return Ok(());
        };
        if kind == "inbox" || kind == "archive" || kind == "bookmarks" {
            return Err("内置分组不能删除".into());
        }
        if let Some(inbox) = inbox_group_id(&core.db, &ws) {
            let _ = core.db.execute(
                "UPDATE nodes SET group_id = ?1 WHERE group_id = ?2",
                params![inbox, group_id],
            );
        }
        let _ = core.db.execute("DELETE FROM groups WHERE id = ?1", params![group_id]);
    }
    emit_state(shell);
    Ok(())
}

fn archive_group_internal(shell: &Shell, group_id: &str) -> Result<(), String> {
    if group_id == INCOGNITO_GROUP {
        return Err("无痕标签不能归档，关闭即销毁".into());
    }
    let now = now_ms();
    let labels: Vec<String> = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let Some(ws) = core
            .db
            .query_row(
                "SELECT workspace_id FROM groups WHERE id = ?1",
                params![group_id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
        else {
            return Ok(());
        };
        let Some(archive) = archive_group_id(&core.db, &ws) else {
            return Ok(());
        };
        let bookmarks = bookmarks_group_id(&core.db, &ws);
        let ids: Vec<(String, bool)> = {
            let mut stmt = core
                .db
                .prepare("SELECT id, retained FROM nodes WHERE group_id = ?1")
                .unwrap();
            let rows = stmt
                .query_map(params![group_id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)))
                .unwrap();
            rows.filter_map(|r| r.ok()).collect()
        };
        let mut labels = Vec::new();
        for (nid, retained) in &ids {
            if let Some(rt) = core.tabs.remove(nid) {
                if let Some(l) = rt.label {
                    core.label_map.remove(&l);
                    labels.push(l);
                }
            }
            let target = if *retained {
                bookmarks.clone().unwrap_or_else(|| archive.clone())
            } else {
                archive.clone()
            };
            let _ = core.db.execute(
                "UPDATE nodes SET state = 'archived', archived_at = ?1, pinned = 0, group_id = ?2 WHERE id = ?3",
                params![now, target, nid],
            );
            let _ = core.db.execute(
                "UPDATE nodes SET parent_id = NULL WHERE parent_id = ?1",
                params![nid],
            );
        }
        if let Some(act) = core.active.get(&ws).cloned().flatten() {
            if ids.iter().any(|(id, _)| id == &act) {
                core.active.insert(ws.clone(), None);
                let _ = set_setting(&core.db, "last_active", &format!("{}|", ws));
            }
        }
        labels
    };
    for l in labels {
        shell.close_webview(&l);
    }
    emit_state(shell);
    Ok(())
}

fn cold_group_internal(shell: &Shell, group_id: &str) -> Result<(), String> {
    let ids: Vec<String> = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let active = core.active_id();
        core.tabs
            .iter()
            .filter(|(id, rt)| {
                rt.label.is_some()
                    && Some((*id).clone()) != active
                    && if group_id == INCOGNITO_GROUP {
                        rt.incognito
                    } else {
                        get_node(&core.db, id)
                            .map(|n| n.group_id == group_id && !n.pinned)
                            .unwrap_or(false)
                    }
            })
            .map(|(id, _)| id.clone())
            .collect()
    };
    for id in ids {
        make_cold(shell, &id);
    }
    if cfg!(target_os = "windows") && group_id == INCOGNITO_GROUP {
        let still_loaded = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            !core.loaded_incognito_ids().is_empty()
        };
        if still_loaded {
            emit_toast(
                shell,
                "info",
                "已保留一个无痕标签温存",
                "Windows 上销毁最后一个无痕 WebView 会清除会话登录态；关闭无痕工作区才会销毁会话。",
            );
        }
    }
    Ok(())
}

/// Move a tab directly into the archive group: stop its webview, mark it archived
/// (same shape as closing a retained tab) and hand focus to the next remaining tab.
fn archive_node_internal(shell: &Shell, id: &str) -> Result<(), String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.is_incognito_tab(id) {
            return Err("无痕标签不能归档，关闭即销毁".into());
        }
    }
    let now = now_ms();
    let (label, next, navigate, cancelled_perms) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let Some(node) = get_node(&core.db, id) else {
            return Ok(());
        };
        if node.kind == "folder" {
            return Ok(());
        }
        if node.state == "archived" {
            return Ok(());
        }
        let navigate = core.workspace == node.workspace_id;
        let ws = node.workspace_id.clone();
        let target = if node.retained {
            bookmarks_group_id(&core.db, &ws).or_else(|| archive_group_id(&core.db, &ws))
        } else {
            archive_group_id(&core.db, &ws)
        };
        let Some(target) = target else {
            return Ok(());
        };
        let label = core.tabs.remove(id).and_then(|rt| rt.label).map(|l| {
            core.label_map.remove(&l);
            l
        });
        let _ = core.db.execute(
            "UPDATE nodes SET state = 'archived', archived_at = ?1, pinned = 0, group_id = ?2, parent_id = NULL WHERE id = ?3",
            params![now, target, id],
        );
        let _ = core.db.execute(
            "UPDATE nodes SET parent_id = NULL WHERE parent_id = ?1",
            params![id],
        );
        let was_active = core.active.get(&ws).cloned().flatten().as_deref() == Some(id);
        let mut next = None;
        if was_active {
            let nxt: Option<String> = core
                .db
                .query_row(
                    "SELECT id FROM nodes WHERE workspace_id = ?1 AND state != 'archived' ORDER BY accessed_at DESC LIMIT 1",
                    params![ws],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            core.active.insert(ws.clone(), nxt.clone());
            let _ = set_setting(
                &core.db,
                "last_active",
                &format!("{}|{}", ws, nxt.clone().unwrap_or_default()),
            );
            next = nxt;
        }
        let labels: Vec<String> = label.iter().cloned().collect();
        let cancelled_perms = core.forget_tab_ephemera(&[id.to_string()], &labels);
        (label, next, navigate, cancelled_perms)
    };
    emit_permission_cancelled(shell, cancelled_perms);
    if let Some(l) = label {
        shell.close_webview(&l);
    }
    match next {
        Some(nid) if navigate => activate_tab_internal(shell, &nid)?,
        _ => emit_state(shell),
    }
    Ok(())
}

fn move_tab_internal(
    shell: &Shell,
    id: &str,
    group_id: &str,
    parent_id: Option<String>,
) -> Result<(), String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.is_incognito_tab(id) || group_id == INCOGNITO_GROUP {
            return Err("无痕标签不能移出无痕工作区".into());
        }
        if let Some(node) = get_node(&core.db, id) {
            if node.kind == "folder" {
                return Err("书签目录暂不支持拖动".into());
            }
        }
        if let Some(pid) = parent_id.as_deref() {
            if pid != id {
                if let Some(p) = get_node(&core.db, pid) {
                    if p.kind == "folder" {
                        return Err("暂不支持把标签移入书签目录".into());
                    }
                }
            }
        }
    }
    let (target_is_archive, target_is_bookmarks) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let Some(node) = get_node(&core.db, id) else {
            return Ok(());
        };
        let kind: Option<String> = core
            .db
            .query_row(
                "SELECT kind FROM groups WHERE id = ?1 AND workspace_id = ?2",
                params![group_id, node.workspace_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        match kind.as_deref() {
            Some("archive") => (true, false),
            Some("bookmarks") => (false, true),
            Some(_) => (false, false),
            None => return Err("目标分组无效".into()),
        }
    };
    if target_is_archive {
        return archive_node_internal(shell, id);
    }
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if get_node(&core.db, id).is_none() {
            return Ok(());
        }
        let parent = parent_id.filter(|p| p != id);
        let now = now_ms();
        // Dragging into 收藏 means bookmarking; dragging an archived node out
        // restores it as a cold tab in the target group.
        let _ = core.db.execute(
            "UPDATE nodes SET group_id = ?1, parent_id = ?2, retained = MAX(retained, ?5), \
             state = CASE WHEN state = 'archived' THEN 'cold' ELSE state END, \
             archived_at = CASE WHEN state = 'archived' THEN NULL ELSE archived_at END, \
             accessed_at = CASE WHEN state = 'archived' THEN ?4 ELSE accessed_at END \
             WHERE id = ?3",
            params![group_id, parent, id, now, if target_is_bookmarks { 1 } else { 0 }],
        );
    }
    emit_state(shell);
    Ok(())
}

fn create_workspace_internal(shell: &Shell, name: &str) -> Result<(), String> {
    let id = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let sort: i64 = core
            .db
            .query_row("SELECT COALESCE(MAX(sort), 0) + 1 FROM workspaces", [], |r| r.get(0))
            .unwrap_or(1);
        let id = new_id("w");
        let now = now_ms();
        core.db
            .execute(
                "INSERT INTO workspaces (id, name, color, isolated, sort, created_at) VALUES (?1, ?2, 'pine', 0, ?3, ?4)",
                params![id, name, sort, now],
            )
            .map_err(|e| e.to_string())?;
        create_builtin_groups(&core.db, &id)?;
        if core.in_incognito() {
            core.prev_workspace = Some(id.clone());
        }
        core.workspace = id.clone();
        let _ = set_setting(&core.db, "active_workspace", &id);
        id
    };
    let _ = id;
    // hide every loaded webview; new workspace has no active tab yet
    hide_all_webviews(shell);
    emit_state(shell);
    Ok(())
}

fn hide_all_webviews(shell: &Shell) {
    let labels: Vec<String> = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs.values().filter_map(|r| r.label.clone()).collect()
    };
    shell.run_on_main(move |ms| {
        for l in labels {
            if let Some(wv) = ms.webviews.get(&l) {
                crate::shell::webview::set_page_visible(wv, false);
            }
        }
    });
}

fn switch_workspace_internal(shell: &Shell, id: &str) -> Result<(), String> {
    if id == INCOGNITO_WS {
        enter_incognito_internal(shell, None)?;
        return Ok(());
    }
    let target_active: Option<String>;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let exists: bool = core
            .db
            .query_row("SELECT 1 FROM workspaces WHERE id = ?1", params![id], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some();
        if !exists {
            return Err("工作区不存在".into());
        }
        if core.workspace == id {
            return Ok(());
        }
        if core.in_incognito() {
            core.prev_workspace = Some(id.to_string());
        }
        core.workspace = id.to_string();
        let _ = set_setting(&core.db, "active_workspace", id);
        target_active = core.active.get(id).cloned().flatten();
    }
    hide_all_webviews(shell);
    match target_active {
        Some(tid) => {
            let st = shell.state();
            let valid = {
                let core = st.0.lock().unwrap();
                get_node(&core.db, &tid)
                    .map(|n| n.state != "archived" && n.workspace_id == id)
                    .unwrap_or(false)
            };
            if valid {
                let _ = activate_tab_internal(shell, &tid);
            } else {
                let st = shell.state();
                let mut core = st.0.lock().unwrap();
                core.active.insert(id.to_string(), None);
                drop(core);
                emit_state(shell);
            }
        }
        None => emit_state(shell),
    }
    Ok(())
}

fn delete_workspace_internal(shell: &Shell, id: &str) -> Result<(), String> {
    if id == INCOGNITO_WS {
        close_incognito_internal(shell)?;
        return Ok(());
    }
    let (labels, next_ws, cancelled_perms) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let total: i64 = core
            .db
            .query_row("SELECT COUNT(*) FROM workspaces", [], |r| r.get(0))
            .unwrap_or(0);
        if total <= 1 {
            return Err("至少保留一个工作区".into());
        }
        let ids: Vec<String> = {
            let mut stmt = core
                .db
                .prepare("SELECT id FROM nodes WHERE workspace_id = ?1")
                .unwrap();
            let rows = stmt.query_map(params![id], |r| r.get(0)).unwrap();
            rows.filter_map(|r| r.ok()).collect()
        };
        let mut labels = Vec::new();
        for nid in &ids {
            if let Some(rt) = core.tabs.remove(nid) {
                if let Some(l) = rt.label {
                    core.label_map.remove(&l);
                    labels.push(l);
                }
            }
        }
        let _ = core.db.execute("DELETE FROM nodes WHERE workspace_id = ?1", params![id]);
        let _ = core.db.execute("DELETE FROM groups WHERE workspace_id = ?1", params![id]);
        let _ = core.db.execute("DELETE FROM workspaces WHERE id = ?1", params![id]);
        core.active.remove(id);
        let mut next_ws = None;
        if core.workspace == id {
            let first: Option<String> = core
                .db
                .query_row(
                    "SELECT id FROM workspaces ORDER BY sort ASC, created_at ASC LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            if let Some(f) = first {
                core.workspace = f.clone();
                let _ = set_setting(&core.db, "active_workspace", &f);
                next_ws = Some(f);
            }
        }
        if core.prev_workspace.as_deref() == Some(id) {
            core.prev_workspace = core
                .db
                .query_row(
                    "SELECT id FROM workspaces ORDER BY sort ASC, created_at ASC LIMIT 1",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .ok()
                .flatten();
        }
        let cancelled_perms = core.forget_tab_ephemera(&ids, &labels);
        (labels, next_ws, cancelled_perms)
    };
    emit_permission_cancelled(shell, cancelled_perms);
    for l in labels {
        shell.close_webview(&l);
    }
    if let Some(ws) = next_ws {
        let _ = switch_workspace_internal(shell, &ws);
    } else {
        emit_state(shell);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Downloads
// ---------------------------------------------------------------------------

/// Effective download directory for a stored setting value: the user's
/// custom absolute path, or `<platform Downloads>/Pinea` when unset.
pub(crate) fn effective_download_dir(custom: &str) -> PathBuf {
    let custom = custom.trim();
    if !custom.is_empty() && std::path::Path::new(custom).is_absolute() {
        PathBuf::from(custom)
    } else {
        default_download_dir().join("Pinea")
    }
}

pub(crate) fn downloads_dir(shell: &Shell) -> PathBuf {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    effective_download_dir(&load_settings(&core.db).download_dir)
}

/// Native folder picker for 设置 → 下载 → 保存位置. Runs the dialog on the
/// main thread (AppKit/GTK require it) while the IPC worker waits; a
/// cancelled dialog leaves the setting untouched.
pub fn pick_download_dir(shell: &Shell) -> Result<Snapshot, String> {
    let current = downloads_dir(shell);
    let picked = shell
        .run_on_main_blocking(move |_ms| {
            rfd::FileDialog::new()
                .set_title("选择下载保存位置")
                .set_directory(&current)
                .pick_folder()
        })
        .flatten();
    if let Some(dir) = picked {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        set_setting(&core.db, "download_dir", &dir.to_string_lossy())?;
    }
    emit_state(shell);
    Ok(snapshot_now(shell))
}

/// Open a downloaded file with the OS default app (`reveal == false`), or
/// show it selected in its folder (`reveal == true`). The path comes from
/// a download record / toast action in the trusted shell UI; we still
/// require it to be an existing file so a stale record errors cleanly
/// instead of launching whatever now sits at that path's parent.
pub fn open_download_path(path: &str, reveal: bool) -> Result<(), String> {
    let path = std::path::Path::new(path);
    if !path.is_file() {
        return Err("文件不存在".into());
    }
    open_path_os(path, reveal)
}

#[cfg(target_os = "macos")]
fn open_path_os(path: &std::path::Path, reveal: bool) -> Result<(), String> {
    let mut cmd = std::process::Command::new("open");
    if reveal {
        cmd.arg("-R");
    }
    cmd.arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开失败：{e}"))
}

#[cfg(target_os = "windows")]
fn open_path_os(path: &std::path::Path, reveal: bool) -> Result<(), String> {
    if reveal {
        // explorer /select,<path> opens the folder with the file selected.
        // The whole switch+path is one argument; explorer parses it itself.
        return std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", path.to_string_lossy()))
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("打开失败：{e}"));
    }
    // ShellExecuteW with the "open" verb = double-click semantics, without
    // going through cmd.exe (whose quoting would mangle & ^ % in names).
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    };
    let verb = wide(std::ffi::OsStr::new("open"));
    let file = wide(path.as_os_str());
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Per docs, a return value > 32 means success.
    if rc as isize > 32 {
        Ok(())
    } else {
        Err("打开失败：系统没有可打开此文件的应用".into())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn open_path_os(path: &std::path::Path, reveal: bool) -> Result<(), String> {
    // No portable "select in file manager" on Linux; open the folder.
    let target = if reveal {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    std::process::Command::new("xdg-open")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开失败：{e}"))
}

/// Platform default download directory (dirs::download_dir /
/// SHGetKnownFolderPath).
fn default_download_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Com::CoTaskMemFree;
        use windows_sys::Win32::UI::Shell::{SHGetKnownFolderPath, FOLDERID_Downloads};
        unsafe {
            let mut ptr: *mut u16 = std::ptr::null_mut();
            let hr = SHGetKnownFolderPath(
                &FOLDERID_Downloads,
                0,
                std::ptr::null_mut(),
                &mut ptr,
            );
            if hr == 0 && !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let s = std::ffi::OsString::from_wide(std::slice::from_raw_parts(ptr, len));
                CoTaskMemFree(ptr as *const c_void);
                return PathBuf::from(s);
            }
            if !ptr.is_null() {
                CoTaskMemFree(ptr as *const c_void);
            }
        }
        if let Ok(p) = std::env::var("USERPROFILE") {
            return PathBuf::from(p).join("Downloads");
        }
        std::env::temp_dir()
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join("Downloads");
        }
        std::env::temp_dir()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DOWNLOAD_DIR") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg);
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join("Downloads");
        }
        std::env::temp_dir()
    }
}

fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if "/\\:*?\"<>|\0".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "download".into()
    } else {
        cleaned.chars().take(120).collect()
    }
}

fn unique_path(dir: &std::path::Path, filename: &str) -> PathBuf {
    let mut candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let path = std::path::Path::new(filename);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("download");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    for i in 1..1000 {
        let name = if ext.is_empty() {
            format!("{stem} ({i})")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        candidate = dir.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}", now_ms()))
}

/// Advisory risk classification for a download. It never blocks: the browser
/// only surfaces a hint and leaves the decision to the user.
///
/// - "high": last suffix is an executable, installer, or script;
/// - "caution": macro-enabled Office document, disguised double extension,
///   or an unencrypted plain-HTTP download.
fn download_risk(filename: &str, url: &str) -> (&'static str, String) {
    let lower = filename.trim().to_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let high_label = match ext {
        "exe" | "msi" | "msp" | "com" | "scr" | "pif" | "cpl" | "dll" | "lnk" | "reg" => {
            Some("可执行文件或安装程序")
        }
        "bat" | "cmd" | "ps1" | "psm1" | "vbs" | "vbe" | "js" | "jse" | "wsf" | "wsh"
        | "hta" => Some("脚本文件"),
        "jar" => Some("Java 程序包"),
        "app" | "dmg" | "pkg" | "command" | "sh" => Some("macOS 安装包或脚本"),
        _ => None,
    };
    let mut notes: Vec<String> = Vec::new();
    if let Some(label) = high_label {
        notes.push(label.to_string());
        let parts: Vec<&str> = lower.split('.').collect();
        if parts.len() >= 3 {
            let prev = parts[parts.len() - 2];
            let doc_like = matches!(
                prev,
                "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "jpg"
                    | "jpeg" | "png" | "gif" | "zip" | "rar" | "7z" | "mp4" | "mp3"
            );
            if doc_like {
                notes.push(format!("双扩展名（.{prev}.{ext}）可能伪装文件类型"));
            }
        }
    } else if matches!(ext, "docm" | "xlsm" | "pptm") {
        notes.push("可能包含宏的 Office 文档".to_string());
    }
    if url.starts_with("http://") {
        notes.push("下载连接未加密（HTTP）".to_string());
    }
    if notes.is_empty() {
        return ("", String::new());
    }
    let level = if high_label.is_some() { "high" } else { "caution" };
    (level, notes.join("；"))
}

pub(crate) fn prepare_download(
    shell: &Shell,
    tab_id: &str,
    url: &str,
    suggested: Option<&str>,
) -> Option<PathBuf> {
    // Prefer the server/WebView suggested name (Content-Disposition), fall back to URL path.
    let raw_name = suggested
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            url::Url::parse(url).ok().and_then(|u| {
                u.path_segments()
                    .and_then(|s| s.last().map(|x| x.to_string()))
                    .filter(|s| !s.is_empty())
            })
        })
        .unwrap_or_else(|| "download".into());
    let mut filename = sanitize_filename(&raw_name);

    // Read settings and verify the tab is still alive before any dialog:
    // a late callback from a closed tab/session must neither pop a save
    // dialog nor fall through to a persisted normal download record.
    let (custom_dir, ask) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if !core.tabs.contains_key(tab_id) {
            return None;
        }
        let settings = load_settings(&core.db);
        (settings.download_dir, settings.download_ask)
    };
    let dir = effective_download_dir(&custom_dir);

    let path = if ask {
        // 每次下载前询问保存位置：原生另存为对话框，取消即取消下载。
        // The wry download-started handler runs on the UI thread on
        // macOS/Windows/Linux, so the modal dialog can run inline; if a
        // future engine calls from elsewhere, hop to the main thread.
        let start_dir = if dir.is_dir() {
            dir.clone()
        } else {
            default_download_dir()
        };
        let dialog_name = filename.clone();
        let dialog = move || {
            rfd::FileDialog::new()
                .set_title("保存下载文件")
                .set_directory(&start_dir)
                .set_file_name(&dialog_name)
                .save_file()
        };
        let picked = if shell.is_main_thread() {
            dialog()
        } else {
            shell.run_on_main_blocking(move |_ms| dialog()).flatten()
        };
        let picked = picked?;
        // The user may have renamed the file in the dialog.
        if let Some(name) = picked.file_name().and_then(|n| n.to_str()) {
            if !name.is_empty() {
                filename = name.to_string();
            }
        }
        picked
    } else {
        let dir = match std::fs::create_dir_all(&dir) {
            Ok(()) => dir,
            Err(_) if !custom_dir.is_empty() => {
                // Custom directory vanished / not writable (unplugged
                // drive, permission): fall back to the default instead of
                // silently dropping the download, and say so.
                let fallback = default_download_dir().join("Pinea");
                if std::fs::create_dir_all(&fallback).is_err() {
                    return None;
                }
                emit_toast(
                    shell,
                    "warn",
                    "下载目录不可用",
                    &format!(
                        "{} 无法写入，已改存到 {}",
                        dir.to_string_lossy(),
                        fallback.to_string_lossy()
                    ),
                );
                fallback
            }
            Err(_) => return None,
        };
        unique_path(&dir, &filename)
    };
    let now = now_ms();
    let mut download_id: Option<i64> = None;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if !core.tabs.contains_key(tab_id) {
            return None;
        }
        if core.is_incognito_tab(tab_id) {
            // Session-only record; the file itself stays on disk (Chrome
            // semantics, stated in the UI), the record dies with the session.
            let (risk, risk_reason) = download_risk(&filename, url);
            if let Some(session) = core.incognito.as_mut() {
                let id = session.next_download_id;
                session.next_download_id -= 1;
                session.download_tabs.insert(id, tab_id.to_string());
                session.downloads.push(DownloadView {
                    id,
                    url: url.to_string(),
                    filename: filename.clone(),
                    path: path.to_string_lossy().to_string(),
                    state: "downloading".into(),
                    created_at: now,
                    risk: risk.to_string(),
                    risk_reason,
                });
                download_id = Some(id);
            }
        } else if core
            .db
            .execute(
                "INSERT INTO downloads (url, filename, path, state, created_at) VALUES (?1, ?2, ?3, 'downloading', ?4)",
                params![url, filename, path.to_string_lossy().to_string(), now],
            )
            .is_ok()
        {
            download_id = Some(core.db.last_insert_rowid());
        }
        if let Some(rt) = core.tabs.get_mut(tab_id) {
            rt.downloading = true;
        }
    }
    if let Some(id) = download_id {
        crate::download_ctl::bind_new(id, tab_id, url, &filename, &path);
    }
    emit_state(shell);
    if let Some(id) = download_id {
        spawn_download_progress(shell, id, &filename, path.clone());
    }
    let (risk, reason) = download_risk(&filename, url);
    if risk == "high" {
        emit_toast(
            shell,
            "warn",
            "下载风险提示",
            &format!("{}：{}，打开前请确认来源", filename, reason),
        );
    }
    Some(path)
}

/// Smoothed transfer rate for the downloads progress poller.
#[derive(Default)]
struct TransferRate {
    speed: f64,
    last_bytes: u64,
}

impl TransferRate {
    /// Feeds a byte counter sample taken `dt` seconds after the previous one
    /// and returns the smoothed bytes-per-second estimate. A stalled tick
    /// decays the estimate instead of snapping to zero.
    fn sample(&mut self, dt: f64, bytes: u64) -> u64 {
        if dt > 0.0 {
            let instant = bytes.saturating_sub(self.last_bytes) as f64 / dt;
            self.speed = if self.speed == 0.0 {
                instant
            } else {
                self.speed * 0.6 + instant * 0.4
            };
        }
        self.last_bytes = bytes;
        self.speed.max(0.0).round() as u64
    }
}

fn file_len(path: &std::path::Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn emit_download_progress(shell: &Shell, id: i64, filename: &str, received: u64, speed: u64) {
    let _ = shell.emit(
        "download-progress",
        serde_json::json!({
            "id": id,
            "filename": filename,
            "received": received,
            "speed": speed,
        }),
    );
}

/// Polls the growing destination file while a download is active and emits
/// `download-progress` events for the shell UI. wry does not expose engine
/// progress callbacks, but the engine writes straight to the destination
/// path chosen in `prepare_download`. The download's state (DB row or
/// incognito record) is the stop signal, set by `finish_download`.
pub(crate) fn spawn_download_progress(shell: &Shell, id: i64, filename: &str, path: PathBuf) {
    let shell = shell.clone();
    let filename = filename.to_string();
    std::thread::spawn(move || {
        let mut rate = TransferRate::default();
        let mut last_at = std::time::Instant::now();
        let bytes = file_len(&path);
        emit_download_progress(&shell, id, &filename, bytes, 0);
        rate.sample(0.0, bytes);
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let active = {
                let st = shell.state();
                let core = st.0.lock().unwrap();
                if id < 0 {
                    core.incognito.as_ref().is_some_and(|session| {
                        session
                            .downloads
                            .iter()
                            .any(|d| d.id == id && d.state == "downloading")
                    })
                } else {
                    core.db
                        .query_row(
                            "SELECT state FROM downloads WHERE id = ?1",
                            params![id],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()
                        .ok()
                        .flatten()
                        .as_deref()
                        == Some("downloading")
                }
            };
            if !active {
                break;
            }
            let now = std::time::Instant::now();
            let bytes = file_len(&path);
            let speed = rate.sample(now.duration_since(last_at).as_secs_f64(), bytes);
            last_at = now;
            emit_download_progress(&shell, id, &filename, bytes, speed);
        }
    });
}

pub(crate) fn finish_download(shell: &Shell, tab_id: &str, url: &str, success: bool) {
    // 暂停/停止引起的引擎取消回调不是真正的结束事件，状态由对应操作维护。
    if crate::download_ctl::suppress_finish(shell, tab_id, url) {
        return;
    }
    let filename: String;
    let mut filepath = String::new();
    let mut incognito_download = false;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let state = if success { "done" } else { "failed" };
        let session_match = core
            .incognito
            .as_ref()
            .map(|session| {
                session.downloads.iter().any(|d| {
                    d.url == url
                        && d.state == "downloading"
                        && session.download_tabs.get(&d.id).map(|t| t.as_str())
                            == Some(tab_id)
                })
            })
            .unwrap_or(false);
        let tombstone_pos = core
            .closed_incognito_downloads
            .iter()
            .position(|(tid, u)| tid == tab_id && u == url);
        if core.is_incognito_tab(tab_id)
            || core.was_closed_incognito_tab(tab_id)
            || session_match
            || tombstone_pos.is_some()
        {
            incognito_download = true;
            if let Some(pos) = tombstone_pos {
                core.closed_incognito_downloads.remove(pos);
            }
            let mut name = "文件".to_string();
            let mut fpath = String::new();
            if let Some(session) = core.incognito.as_mut() {
                let download_tabs = session.download_tabs.clone();
                if let Some(d) = session
                    .downloads
                    .iter_mut()
                    .rev()
                    .find(|d| {
                        d.url == url
                            && d.state == "downloading"
                            && download_tabs.get(&d.id).map(|t| t.as_str())
                                == Some(tab_id)
                    })
                {
                    d.state = state.to_string();
                    name = d.filename.clone();
                    fpath = d.path.clone();
                }
            }
            filename = name;
            filepath = fpath;
        } else {
            let _ = core.db.execute(
                "UPDATE downloads SET state = ?1 WHERE id = (SELECT id FROM downloads WHERE url = ?2 AND state = 'downloading' ORDER BY created_at DESC LIMIT 1)",
                params![state, url],
            );
            let row: Option<(String, String)> = core
                .db
                .query_row(
                    "SELECT filename, path FROM downloads WHERE url = ?1 ORDER BY created_at DESC LIMIT 1",
                    params![url],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()
                .flatten();
            match row {
                Some((name, fpath)) => {
                    filename = name;
                    filepath = fpath;
                }
                None => filename = "文件".into(),
            }
        }
        if let Some(rt) = core.tabs.get_mut(tab_id) {
            rt.downloading = false;
        }
    }
    // A late finish for a closed incognito session stays silent: naming
    // the file in a normal-workspace toast would leak it after close.
    let session_gone = incognito_download && {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.incognito.is_none()
    };
    crate::download_ctl::release(tab_id, url);
    if !session_gone {
        if success && !filepath.is_empty() {
            emit_download_toast(shell, &filename, &filepath);
        } else if success {
            emit_toast(shell, "success", "下载完成", &filename);
        } else {
            emit_toast(shell, "error", "下载失败", &filename);
        }
    }
    emit_state(shell);
}

// ---------------------------------------------------------------------------
// Session restore
// ---------------------------------------------------------------------------

/// Called once after the window exists. All persisted live/warm tabs are cold
/// now; re-open the last active tab so the user lands where they left off.
pub fn restore_session(shell: &Shell) {
    let target: Option<String> = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let _ = core
            .db
            .execute("UPDATE nodes SET state = 'cold' WHERE state IN ('live', 'warm')", []);
        let raw = get_setting(&core.db, "last_active").unwrap_or_default();
        let mut parts = raw.splitn(2, '|');
        let ws = parts.next().unwrap_or("");
        let tab = parts.next().unwrap_or("");
        if tab.is_empty() {
            None
        } else {
            get_node(&core.db, tab)
                .filter(|n| n.workspace_id == ws && n.state != "archived")
                .map(|n| n.id)
        }
    };
    if let Some(id) = target {
        let app2 = shell.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            let _ = activate_tab_internal(&app2, &id);
        });
    } else {
        emit_state(shell);
    }
}

// ---------------------------------------------------------------------------
// IPC command handlers
// ---------------------------------------------------------------------------
// Every command here runs on a worker thread (`runtime::spawn_blocking` from
// the shell's `pinea-bridge://` IPC handler), never on the tao/wry main
// thread; webview creation and other main-thread work is posted through the
// `Shell` handle, so the IPC response is not blocked by wry's main thread.

pub fn get_snapshot(shell: &Shell) -> Snapshot {
    snapshot_now(shell)
}

pub fn open_url(shell: &Shell, url: String, opts: Option<OpenOpts>) -> Result<Snapshot, String> {
    open_url_internal(shell, &url, opts.unwrap_or_default())
}

pub fn navigate(shell: &Shell, input: String) -> Result<Snapshot, String> {
    navigate_active_internal(shell, &input)
}

pub fn new_tab(shell: &Shell) -> Result<Snapshot, String> {
    new_tab_internal(shell)
}

pub fn activate_tab(shell: &Shell, id: String) -> Result<Snapshot, String> {
    activate_tab_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn close_tab(shell: &Shell, id: String) -> Result<Snapshot, String> {
    close_tab_internal(shell, &id, false)?;
    Ok(snapshot_now(shell))
}

pub fn delete_node(shell: &Shell, id: String) -> Result<Snapshot, String> {
    close_tab_internal(shell, &id, true)?;
    Ok(snapshot_now(shell))
}

pub fn cold_tab(shell: &Shell, id: String) -> Result<Snapshot, String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.active_id().as_deref() == Some(id.as_str()) {
            return Ok(build_snapshot(&core));
        }
    }
    if !make_cold(shell, &id) {
        emit_toast(
            shell,
            "info",
            "已保留最后一个无痕标签温存",
            "Windows 上销毁它会清除会话登录态；关闭无痕工作区才会销毁会话。",
        );
    }
    Ok(snapshot_now(shell))
}

pub fn go_back(shell: &Shell, id: String) -> Result<Snapshot, String> {
    go_back_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn go_forward(shell: &Shell, id: String) -> Result<Snapshot, String> {
    go_forward_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn toggle_devtools(shell: &Shell) {
    crate::toggle_devtools(shell, None);
}

pub fn close_devtools(shell: &Shell) {
    crate::close_devtools(shell, None);
}

pub fn open_console(shell: &Shell) {
    crate::open_console(shell, None);
}

pub fn reload_hard(shell: &Shell, id: String) -> Result<Snapshot, String> {
    reload_hard_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn reload(shell: &Shell, id: String) -> Result<Snapshot, String> {
    reload_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn zoom_step(shell: &Shell, id: String, delta: f64) -> Result<f64, String> {
    let cur = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tab_zoom(&id)
    };
    let target = if delta == 0.0 { 1.0 } else { cur + delta };
    zoom_internal(shell, &id, target)
}

pub fn toggle_pin(shell: &Shell, id: String) -> Result<Snapshot, String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.is_incognito_tab(&id) {
            drop(core);
            emit_toast(shell, "info", "无痕标签不能固定", "固定会持久保存，与无痕语义冲突。");
            return Ok(snapshot_now(shell));
        }
        if let Some(n) = get_node(&core.db, &id) {
            if n.kind == "folder" {
                drop(core);
                emit_toast(shell, "info", "目录不支持固定", "目录只是书签的归类容器。");
                return Ok(snapshot_now(shell));
            }
            if n.state != "archived" {
                let _ = core
                    .db
                    .execute("UPDATE nodes SET pinned = ?1 WHERE id = ?2", params![if n.pinned { 0 } else { 1 }, id]);
            }
        }
    }
    emit_state(shell);
    Ok(snapshot_now(shell))
}

/// Toggle the "retained" bookmark flag. Sync so `handle_menu` (menu items and
/// shortcuts) can call it directly; the async command wrapper is for the UI.
pub fn toggle_retained_internal(shell: &Shell, id: &str) -> Result<Snapshot, String> {
    // Explicit bookmark from incognito is the one deliberate persistence
    // exception (Chrome semantics): save a retained node into the previous
    // normal workspace's archive group and say so.
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.is_incognito_tab(id) {
            let (url, title) = {
                let rt = core.tabs.get(id).unwrap();
                (rt.current_url.clone(), rt.title.clone())
            };
            let ws = core
                .prev_workspace
                .clone()
                .filter(|w| {
                    core.db
                        .query_row("SELECT 1 FROM workspaces WHERE id = ?1", params![w], |_| Ok(()))
                        .optional()
                        .ok()
                        .flatten()
                        .is_some()
                })
                .or_else(|| {
                    core.db
                        .query_row(
                            "SELECT id FROM workspaces ORDER BY sort ASC, created_at ASC LIMIT 1",
                            [],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()
                        .ok()
                        .flatten()
                });
            let Some(ws) = ws else {
                return Err("找不到普通工作区".into());
            };
            let norm = normalize_url(&url);
            let exists: bool = core
                .db
                .query_row(
                    "SELECT 1 FROM nodes WHERE workspace_id = ?1 AND profile = 'default' AND norm_url = ?2 AND retained = 1 LIMIT 1",
                    params![ws, norm],
                    |_| Ok(()),
                )
                .optional()
                .ok()
                .flatten()
                .is_some();
            if exists {
                drop(core);
                emit_toast(shell, "info", "已在收藏中", &title);
                return Ok(snapshot_now(shell));
            }
            let arch = bookmarks_group_id(&core.db, &ws)
                .or_else(|| archive_group_id(&core.db, &ws))
                .or_else(|| inbox_group_id(&core.db, &ws))
                .ok_or_else(|| "找不到默认分组".to_string())?;
            let now = now_ms();
            let seq = serde_json::to_string(&vec![url.clone()]).unwrap_or_else(|_| "[]".into());
            core.db
                .execute(
                    "INSERT INTO nodes (id, workspace_id, group_id, parent_id, url, norm_url, title, state, pinned, retained, zoom, profile, url_seq, url_idx, created_at, accessed_at, archived_at, scroll_y, visit_count)
                     VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, 'archived', 0, 1, 1.0, 'default', ?7, 0, ?8, ?8, ?8, 0, 1)",
                    params![new_id("n"), ws, arch, url, norm, title, seq, now],
                )
                .map_err(|e| e.to_string())?;
            drop(core);
            emit_state(shell);
            emit_toast(
                shell,
                "success",
                "已收藏到普通工作区",
                "这是显式保存，会持久保留；无痕会话本身仍不留记录。",
            );
            return Ok(snapshot_now(shell));
        }
    }
    let mut toast: Option<(bool, String)> = None;
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if let Some(n) = get_node(&core.db, id) {
            if n.kind == "folder" {
                drop(core);
                emit_toast(shell, "info", "目录不支持收藏", "书签本身已是收藏标记。");
                return Ok(snapshot_now(shell));
            }
            let next = !n.retained;
            // 收藏即进入「收藏」分组；取消收藏时冷存书签回「已归档」，
            // 仍打开的标签回「默认分组」，避免收藏分组混入未收藏条目。
            let target = if next {
                bookmarks_group_id(&core.db, &n.workspace_id)
            } else if n.state == "archived" {
                archive_group_id(&core.db, &n.workspace_id)
            } else {
                inbox_group_id(&core.db, &n.workspace_id)
            };
            let _ = core.db.execute(
                "UPDATE nodes SET retained = ?1, group_id = COALESCE(?2, group_id), parent_id = NULL WHERE id = ?3",
                params![if next { 1 } else { 0 }, target, id],
            );
            let label = if n.title.trim().is_empty() { n.url } else { n.title };
            toast = Some((next, label));
        }
    }
    emit_state(shell);
    if let Some((on, label)) = toast {
        if on {
            emit_toast(shell, "success", "已收藏", &format!("{} · 关闭后归档保留", label));
        } else {
            emit_toast(shell, "info", "已取消收藏", &label);
        }
    }
    Ok(snapshot_now(shell))
}

pub fn toggle_retained(shell: &Shell, id: String) -> Result<Snapshot, String> {
    toggle_retained_internal(shell, &id)
}

pub fn create_group(shell: &Shell, name: String) -> Result<Snapshot, String> {
    let ws = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.workspace.clone()
    };
    let name = name.trim();
    let name = if name.is_empty() { "新分组" } else { name };
    create_group_internal(shell, &ws, name)?;
    Ok(snapshot_now(shell))
}

/// 展开/收起归档组里的书签目录节点。
pub fn toggle_folder_internal(shell: &Shell, id: &str) -> Result<(), String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let changed = core
            .db
            .execute(
                "UPDATE nodes SET collapsed = CASE WHEN collapsed = 1 THEN 0 ELSE 1 END
                 WHERE id = ?1 AND kind = 'folder'",
                params![id],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err("目录不存在".into());
        }
    }
    emit_state(shell);
    Ok(())
}

pub fn toggle_folder(shell: &Shell, id: String) -> Result<Snapshot, String> {
    toggle_folder_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn rename_group(shell: &Shell, id: String, name: String) -> Result<Snapshot, String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let _ = core.db.execute(
            "UPDATE groups SET name = ?1 WHERE id = ?2 AND kind = 'custom'",
            params![name.trim(), id],
        );
    }
    emit_state(shell);
    Ok(snapshot_now(shell))
}

pub fn delete_group(shell: &Shell, id: String) -> Result<Snapshot, String> {
    delete_group_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn toggle_group(shell: &Shell, id: String) -> Result<Snapshot, String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let _ = core.db.execute(
            "UPDATE groups SET collapsed = 1 - collapsed WHERE id = ?1",
            params![id],
        );
    }
    emit_state(shell);
    Ok(snapshot_now(shell))
}

pub fn archive_group(shell: &Shell, id: String) -> Result<Snapshot, String> {
    archive_group_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn cold_group(shell: &Shell, id: String) -> Result<Snapshot, String> {
    cold_group_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn move_tab(
    shell: &Shell,
    id: String,
    group_id: String,
    parent_id: Option<String>,
) -> Result<Snapshot, String> {
    move_tab_internal(shell, &id, &group_id, parent_id)?;
    Ok(snapshot_now(shell))
}

pub fn restore_archived(shell: &Shell, id: String) -> Result<Snapshot, String> {
    restore_archived_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn open_archived(shell: &Shell, id: String) -> Result<Snapshot, String> {
    open_archived_internal(shell, &id)
}

pub fn create_workspace(shell: &Shell, name: String) -> Result<Snapshot, String> {
    let name = name.trim();
    let name = if name.is_empty() { "新工作区" } else { name };
    create_workspace_internal(shell, name)?;
    Ok(snapshot_now(shell))
}

pub fn switch_workspace(shell: &Shell, id: String) -> Result<Snapshot, String> {
    switch_workspace_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn rename_workspace(shell: &Shell, id: String, name: String) -> Result<Snapshot, String> {
    if id == INCOGNITO_WS {
        return Err("无痕工作区不能重命名".into());
    }
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let _ = core.db.execute(
            "UPDATE workspaces SET name = ?1 WHERE id = ?2",
            params![name.trim(), id],
        );
    }
    emit_state(shell);
    Ok(snapshot_now(shell))
}

pub fn delete_workspace(shell: &Shell, id: String) -> Result<Snapshot, String> {
    delete_workspace_internal(shell, &id)?;
    Ok(snapshot_now(shell))
}

pub fn open_incognito(shell: &Shell, url: Option<String>) -> Result<Snapshot, String> {
    enter_incognito_internal(shell, url.as_deref())
}

pub fn close_incognito(shell: &Shell) -> Result<Snapshot, String> {
    close_incognito_internal(shell)
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    pub loaded_cap: Option<u32>,
    pub warm_min: Option<u32>,
    pub cold_min: Option<u32>,
    pub cache_quota_mb: Option<u32>,
    pub search_engine: Option<String>,
    pub history_days: Option<u32>,
    pub font_size: Option<String>,
    pub adblock_enabled: Option<bool>,
    pub adblock_allowlist: Option<Vec<String>>,
    /// "" resets to the platform default directory; otherwise absolute.
    pub download_dir: Option<String>,
    pub download_ask: Option<bool>,
}

pub fn update_settings(shell: &Shell, patch: SettingsPatch) -> Result<Snapshot, String> {
    if let Some(dir) = &patch.download_dir {
        let dir = dir.trim();
        if !dir.is_empty() && !std::path::Path::new(dir).is_absolute() {
            return Err("下载目录必须是绝对路径".into());
        }
    }
    let font_changed;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let cur = load_settings(&core.db);
        let loaded_cap = patch.loaded_cap.unwrap_or(cur.loaded_cap).clamp(2, 24);
        let warm_min = patch.warm_min.unwrap_or(cur.warm_min).clamp(1, 120);
        let mut cold_min = patch.cold_min.unwrap_or(cur.cold_min).clamp(2, 480);
        if cold_min <= warm_min {
            cold_min = (warm_min + 1).min(480);
        }
        let cache = patch.cache_quota_mb.unwrap_or(cur.cache_quota_mb).clamp(128, 16384);
        let engine = patch.search_engine.unwrap_or(cur.search_engine);
        let history_days = patch.history_days.unwrap_or(cur.history_days).min(3650);
        let font_size = patch
            .font_size
            .as_deref()
            .map(normalize_font_size)
            .unwrap_or_else(|| cur.font_size.clone());
        font_changed = font_size != cur.font_size;
        let _ = set_setting(&core.db, "loaded_cap", &loaded_cap.to_string());
        let _ = set_setting(&core.db, "warm_min", &warm_min.to_string());
        let _ = set_setting(&core.db, "cold_min", &cold_min.to_string());
        let _ = set_setting(&core.db, "cache_quota_mb", &cache.to_string());
        let _ = set_setting(&core.db, "search_engine", &engine);
        let _ = set_setting(&core.db, "history_days", &history_days.to_string());
        let _ = set_setting(&core.db, "font_size", &font_size);
        if let Some(on) = patch.adblock_enabled {
            let _ = set_setting(&core.db, "adblock_enabled", if on { "1" } else { "0" });
        }
        if let Some(dir) = &patch.download_dir {
            let _ = set_setting(&core.db, "download_dir", dir.trim());
        }
        if let Some(ask) = patch.download_ask {
            let _ = set_setting(&core.db, "download_ask", if ask { "1" } else { "0" });
        }
        if let Some(list) = &patch.adblock_allowlist {
            let cleaned: Vec<String> = list
                .iter()
                .map(|d| d.trim().to_ascii_lowercase())
                .filter(|d| !d.is_empty())
                .take(200)
                .collect();
            if let Ok(json) = serde_json::to_string(&cleaned) {
                let _ = set_setting(&core.db, "adblock_allowlist", &json);
            }
        }
        if font_changed {
            // Shell zoom drives both the UI's typography/spacing and the bounds
            // of child page webviews, so update the cached layout zoom together.
            let ui_zoom = shell_effective_zoom(&font_size);
            let collapsed = core.sidebar_w <= 0.5;
            core.ui_zoom = ui_zoom;
            if !collapsed {
                core.sidebar_w = SIDEBAR_W * ui_zoom;
            }
            if core.ai_panel_w > 0.5 {
                core.ai_panel_w = core.ai_panel_base_w * ui_zoom;
            }
        }
        // Native interception consults the live cache per request, so a
        // toggle/allowlist change applies to already-open tabs.
        let now = load_settings(&core.db);
        crate::adblock::set_live_settings(now.adblock_enabled, now.adblock_allowlist.clone());
        // Page-level guard scripts bake the settings snapshot per tab; update
        // open tabs' injected scripts and adjust the current document live.
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        crate::shell::webview::refresh_adblock_tabs(
            shell,
            cur.adblock_enabled,
            &cur.adblock_allowlist,
            now.adblock_enabled,
            &now.adblock_allowlist,
        );
        // macOS native rule lists are snapshots; sync already-open tabs.
        #[cfg(target_os = "macos")]
        crate::shell::webview::sync_mac_adblock_tabs(shell);
        // Apply retention immediately so shrinking the window is observable.
        prune_history(&core.db, history_days);
    }
    if font_changed {
        apply_shell_zoom(shell);
        reapply_all_page_zooms(shell);
        apply_layout(shell);
    }
    emit_state(shell);
    Ok(snapshot_now(shell))
}

pub fn add_whitelist(shell: &Shell, domain: String) -> Result<Snapshot, String> {
    let d = domain
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("")
        .to_lowercase();
    if !d.is_empty() {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let mut list = load_settings(&core.db).whitelist;
        if !list.contains(&d) {
            list.push(d);
        }
        let _ = set_setting(&core.db, "whitelist", &serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()));
    }
    emit_state(shell);
    Ok(snapshot_now(shell))
}

pub fn remove_whitelist(shell: &Shell, domain: String) -> Result<Snapshot, String> {
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let mut list = load_settings(&core.db).whitelist;
        list.retain(|d| d != &domain);
        let _ = set_setting(&core.db, "whitelist", &serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()));
    }
    emit_state(shell);
    Ok(snapshot_now(shell))
}

pub fn set_sidebar(shell: &Shell, collapsed: bool) -> Result<(), String> {
    set_sidebar_internal(shell, collapsed)
}

pub fn set_overlay(shell: &Shell, open: bool) {
    set_overlay_internal(shell, open);
}

pub fn history_list(
    shell: &Shell,
    query: Option<String>,
    offset: Option<i64>,
    limit: Option<i64>,
) -> Result<HistoryPage, String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    if core.in_incognito() {
        // Normal history is not shown inside incognito.
        return Ok(HistoryPage {
            items: Vec::new(),
            total: 0,
        });
    }
    let offset = offset.unwrap_or(0).max(0);
    let limit = limit.unwrap_or(100).clamp(1, 500);
    let q = query.unwrap_or_default();
    let q = q.trim();
    let map = |r: &rusqlite::Row<'_>| {
        let url: String = r.get(1)?;
        let domain: String = r.get(3)?;
        Ok(HistoryView {
            id: r.get(0)?,
            title: r.get(2)?,
            domain: if domain.is_empty() { domain_of(&url) } else { domain },
            url,
            visited_at: r.get(4)?,
        })
    };
    let mut items = Vec::new();
    let total: i64;
    if q.is_empty() {
        total = core
            .db
            .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))
            .unwrap_or(0);
        if let Ok(mut stmt) = core.db.prepare(
            "SELECT id, url, title, domain, visited_at FROM history ORDER BY visited_at DESC, id DESC LIMIT ?1 OFFSET ?2",
        ) {
            if let Ok(rows) = stmt.query_map(params![limit, offset], map) {
                items = rows.filter_map(|r| r.ok()).collect();
            }
        }
    } else {
        let pat = format!(
            "%{}%",
            q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
        );
        total = core
            .db
            .query_row(
                "SELECT COUNT(*) FROM history WHERE url LIKE ?1 ESCAPE '\\' OR title LIKE ?1 ESCAPE '\\'",
                params![pat],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if let Ok(mut stmt) = core.db.prepare(
            "SELECT id, url, title, domain, visited_at FROM history WHERE url LIKE ?1 ESCAPE '\\' OR title LIKE ?1 ESCAPE '\\' ORDER BY visited_at DESC, id DESC LIMIT ?2 OFFSET ?3",
        ) {
            if let Ok(rows) = stmt.query_map(params![pat, limit, offset], map) {
                items = rows.filter_map(|r| r.ok()).collect();
            }
        }
    }
    Ok(HistoryPage { items, total })
}

pub fn history_delete(shell: &Shell, ids: Vec<i64>) -> Result<(), String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    if let Ok(mut stmt) = core.db.prepare("DELETE FROM history WHERE id = ?1") {
        for id in ids {
            let _ = stmt.execute(params![id]);
        }
    }
    Ok(())
}

pub fn history_clear(shell: &Shell) -> Result<(), String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    core.db
        .execute("DELETE FROM history", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn search(shell: &Shell, query: String) -> SearchResults {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    if core.in_incognito() {
        // No history or normal-tab suggestions inside incognito; the shell
        // searches the session's own tabs from the snapshot.
        return SearchResults {
            tabs: vec![],
            history: vec![],
        };
    }
    let q = query.trim();
    if q.is_empty() {
        return SearchResults {
            tabs: vec![],
            history: vec![],
        };
    }
    let pat = format!(
        "%{}%",
        q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
    );
    let mut tabs = Vec::new();
    if let Ok(mut stmt) = core.db.prepare(
        "SELECT n.id, n.title, n.url, n.state, n.accessed_at, n.pinned, n.retained, w.name, g.name
         FROM nodes n
         JOIN workspaces w ON w.id = n.workspace_id
         JOIN groups g ON g.id = n.group_id
         WHERE n.kind != 'folder' AND (n.title LIKE ?1 ESCAPE '\\' OR n.url LIKE ?1 ESCAPE '\\')
         ORDER BY n.accessed_at DESC LIMIT 16",
    ) {
        if let Ok(rows) = stmt.query_map(params![pat], |r| {
            let url: String = r.get(2)?;
            let ws: String = r.get(7)?;
            let grp: String = r.get(8)?;
            Ok(SearchTab {
                id: r.get(0)?,
                title: {
                    let t: String = r.get(1)?;
                    if t.is_empty() {
                        domain_of(&url)
                    } else {
                        t
                    }
                },
                url: url.clone(),
                domain: domain_of(&url),
                state: r.get(3)?,
                accessed_at: r.get(4)?,
                pinned: r.get::<_, i64>(5)? != 0,
                retained: r.get::<_, i64>(6)? != 0,
                path: format!("{} / {}", ws, grp),
            })
        }) {
            tabs = rows.filter_map(|r| r.ok()).collect();
        }
    }
    let mut history = Vec::new();
    if let Ok(mut stmt) = core.db.prepare(
        "SELECT url, title, MAX(visited_at) AS v FROM history
         WHERE url LIKE ?1 ESCAPE '\\' OR title LIKE ?1 ESCAPE '\\'
         GROUP BY url ORDER BY v DESC LIMIT 8",
    ) {
        if let Ok(rows) = stmt.query_map(params![pat], |r| {
            Ok(SearchHistory {
                url: r.get(0)?,
                title: r.get(1)?,
                visited_at: r.get(2)?,
            })
        }) {
            history = rows.filter_map(|r| r.ok()).collect();
        }
    }
    SearchResults { tabs, history }
}

#[derive(Serialize)]
pub struct FindResult {
    pub count: usize,
    pub index: i64,
}

pub fn find_in_page(
    shell: &Shell,
    id: String,
    query: String,
    forward: bool,
) -> Result<FindResult, String> {
    let label = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs
            .get(&id)
            .and_then(|r| r.label.clone())
            .ok_or_else(|| "标签未加载".to_string())?
    };
    let q = serde_json::to_string(&query).unwrap_or_else(|_| "\"\"".into());
    let js = format!(
        "window.__qz && window.__qz.find ? window.__qz.find({}, {}) : JSON.stringify({{count:0,index:-1}})",
        q, forward
    );
    let raw = shell
        .eval_sync(&label, &js, Duration::from_millis(700))
        .ok_or_else(|| "webview missing or timeout".to_string())?;
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
    // The eval result is JSON-serialized once more (our JS returns a JSON string).
    let v = match v {
        serde_json::Value::String(inner) => serde_json::from_str(&inner).unwrap_or(serde_json::Value::Null),
        other => other,
    };
    Ok(FindResult {
        count: v.get("count").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
        index: v.get("index").and_then(|x| x.as_i64()).unwrap_or(-1),
    })
}

pub fn clear_find(shell: &Shell, id: String) -> Result<(), String> {
    let label = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.tabs.get(&id).and_then(|r| r.label.clone())
    };
    if let Some(label) = label {
        shell.eval(&label, "window.__qz && window.__qz.clearFind && window.__qz.clearFind()");
    }
    Ok(())
}

/// 设置页的轻量探测：只读 Chrome 的 Bookmarks JSON，不复制历史库。
pub fn chrome_import_probe() -> crate::chrome_import::Probe {
    crate::chrome_import::probe()
}

/// macOS：直接打开「系统设置 → 隐私与安全性 → 完全磁盘访问权限」，
/// 省去用户自己逐级翻菜单。其他平台没有这个隐私开关。
pub fn open_full_disk_access() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("该平台不需要完全磁盘访问权限".into())
    }
}

fn chrome_import_target(shell: &Shell) -> Result<(String, u32), String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    if core.in_incognito() {
        return Err("无痕工作区不能导入 Chrome 数据".into());
    }
    Ok((core.workspace.clone(), load_settings(&core.db).history_days))
}

/// 一次性导入 Chrome 书签与历史。无痕工作区不可触发（导入必须落到普通工作区）。
pub fn chrome_import_run(shell: &Shell) -> Result<crate::chrome_import::Report, String> {
    let (workspace, days) = chrome_import_target(shell)?;
    let cutoff = if days == 0 {
        0
    } else {
        now_ms() - days as i64 * 86_400_000
    };
    // 文件 IO 放在锁外：复制/解析历史库可能较慢，不能阻塞快照读取。
    let collected = crate::chrome_import::collect(cutoff);
    if collected.profiles == 0 {
        if collected.denied {
            return Err("系统阻止读取 Chrome 数据：请在系统设置中允许松针访问 Chrome 数据（macOS 的「完全磁盘访问权限」）后重试".into());
        }
        return Err("未检测到 Chrome 书签或历史".into());
    }
    let report = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        crate::chrome_import::write(&core.db, &workspace, &collected, cutoff, now_ms(), days)?
    };
    emit_state(shell);
    Ok(report)
}

/// 从 Chrome「导出书签」生成的 HTML 文件导入（本机没装 Chrome 时可用）。
pub fn chrome_import_html(
    shell: &Shell,
    html: String,
) -> Result<crate::chrome_import::Report, String> {
    const MAX_HTML: usize = 20 * 1024 * 1024;
    if html.len() > MAX_HTML {
        return Err("书签文件过大（超过 20MB）".into());
    }
    let (workspace, days) = chrome_import_target(shell)?;
    let bookmarks = crate::chrome_import::parse_bookmark_html(&html);
    if bookmarks.is_empty() {
        return Err("文件里没有找到可导入的 http/https 书签".into());
    }
    let collected = crate::chrome_import::Collected {
        bookmarks,
        ..Default::default()
    };
    let report = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        crate::chrome_import::write(&core.db, &workspace, &collected, 0, now_ms(), days)?
    };
    emit_state(shell);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::{
        build_snapshot, download_risk, effective_page_zoom, min_window_width, sanitize_filename,
        shell_effective_zoom, unique_path, zoom_nudge, Core, Runtime, TransferRate,
        INCOGNITO_GROUP, INCOGNITO_WS, WINDOW_MIN_W,
    };
    use crate::db::{normalize_url, open, DownloadView};

    fn incognito_core() -> Core {
        let conn = open(std::path::Path::new(":memory:")).unwrap();
        let mut core = Core::new(conn);
        core.prev_workspace = Some(core.workspace.clone());
        core.ensure_incognito();
        core.workspace = INCOGNITO_WS.to_string();
        let mut rt = Runtime::incognito("https://example.com/private", None, 1_000);
        rt.title = "Private Page".into();
        rt.state = "live".into();
        core.tabs.insert("p_one".into(), rt);
        let rt2 = Runtime::incognito("https://example.com/other", Some("p_one".into()), 2_000);
        core.tabs.insert("p_two".into(), rt2);
        core.active
            .insert(INCOGNITO_WS.to_string(), Some("p_one".into()));
        if let Some(session) = core.incognito.as_mut() {
            session.downloads.push(DownloadView {
                id: -1,
                url: "https://example.com/file.pdf".into(),
                filename: "file.pdf".into(),
                path: "/tmp/file.pdf".into(),
                state: "done".into(),
                created_at: 3_000,
                risk: String::new(),
                risk_reason: String::new(),
            });
        }
        core
    }

    #[test]
    fn snapshot_marks_hover_preloaded_tab_as_preload_not_live() {
        let conn = open(std::path::Path::new(":memory:")).unwrap();
        let mut core = Core::new(conn);
        let ws = core.workspace.clone();
        let gid = crate::db::inbox_group_id(&core.db, &ws).unwrap();
        for (id, state) in [("t1", "live"), ("t2", "cold")] {
            core.db
                .execute(
                    "INSERT INTO nodes (id, workspace_id, group_id, url, norm_url, title, state, created_at, accessed_at)
                     VALUES (?1, ?2, ?3, ?4, ?4, ?1, ?5, 1, 1)",
                    rusqlite::params![id, ws, gid, format!("https://{id}.example/"), state],
                )
                .unwrap();
        }
        let mut r1 = Runtime::from_node(&crate::db::get_node(&core.db, "t1").unwrap());
        r1.label = Some("w1".into());
        r1.state = "live".into();
        r1.revealed = true;
        // Hover-preloaded tab: holds a hidden webview but was never shown.
        let mut r2 = Runtime::from_node(&crate::db::get_node(&core.db, "t2").unwrap());
        r2.label = Some("w2".into());
        r2.state = "live".into();
        r2.revealed = false;
        core.tabs.insert("t1".into(), r1);
        core.tabs.insert("t2".into(), r2);
        core.active.insert(ws, Some("t1".into()));

        let snap = build_snapshot(&core);
        let inbox = snap.groups.iter().find(|g| g.id == gid).unwrap();
        let states: Vec<&str> = inbox.nodes.iter().map(|n| n.state.as_str()).collect();
        assert_eq!(states, vec!["live", "preload"]);
        assert_eq!(snap.counts.live, 1);
        assert_eq!(snap.budget.live, 1);
        assert_eq!(snap.budget.preloaded, 1);
    }

    #[test]
    fn incognito_snapshot_is_runtime_only_and_leaves_no_db_rows() {
        let core = incognito_core();
        let snap = build_snapshot(&core);
        assert!(snap.incognito_active);
        assert_eq!(snap.active_workspace, INCOGNITO_WS);
        assert!(snap.workspaces.iter().any(|w| w.incognito && w.id == INCOGNITO_WS));
        assert_eq!(snap.groups.len(), 1);
        assert_eq!(snap.groups[0].id, INCOGNITO_GROUP);
        assert_eq!(snap.groups[0].kind, "incognito");
        assert_eq!(snap.groups[0].nodes.len(), 2);
        assert!(snap.groups[0].nodes.iter().all(|n| n.incognito));
        // The shell must never fetch an incognito host's favicon itself.
        assert!(snap.groups[0].nodes.iter().all(|n| n.favicon.is_empty()));
        assert!(snap.pinned.is_empty());
        assert!(snap.closed_tabs.is_empty());
        assert_eq!(snap.downloads.len(), 1);
        assert_eq!(snap.downloads[0].id, -1);
        assert_eq!(snap.counts.live, 1);
        assert_eq!(snap.counts.cold, 1);
        // Nothing about the session reached the database.
        for table in ["nodes", "history", "closed_tabs", "downloads", "site_permissions"] {
            let n: i64 = core
                .db
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{table} must stay empty for incognito");
        }
        let ws_rows: i64 = core
            .db
            .query_row(
                "SELECT COUNT(*) FROM workspaces WHERE id = ?1",
                [INCOGNITO_WS],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ws_rows, 0);
    }

    #[test]
    fn normal_snapshot_hides_incognito_downloads_but_lists_session() {
        let mut core = incognito_core();
        core.workspace = core.prev_workspace.clone().unwrap();
        let snap = build_snapshot(&core);
        assert!(snap.incognito_active);
        assert!(snap.workspaces.iter().any(|w| w.incognito));
        // Session downloads are not visible from the normal workspace, and
        // incognito tabs do not appear in its tree.
        assert!(snap.downloads.is_empty());
        assert!(snap
            .groups
            .iter()
            .flat_map(|g| g.nodes.iter())
            .all(|n| !n.incognito));
    }

    #[test]
    fn incognito_dedupe_is_scoped_to_the_session() {
        let core = incognito_core();
        assert_eq!(
            core.find_incognito_by_norm(&normalize_url("https://example.com/private/"))
                .as_deref(),
            Some("p_one")
        );
        assert!(core
            .find_incognito_by_norm(&normalize_url("https://example.com/never-opened"))
            .is_none());
    }

    #[test]
    fn incognito_keeper_is_most_recent_loaded_tab() {
        let mut core = incognito_core();
        // p_one is live in the fixture but has no webview label yet.
        assert!(core.incognito_keeper_id().is_none());
        core.tabs.get_mut("p_one").unwrap().label = Some("w1".into());
        assert!(core.is_last_loaded_incognito("p_one"));
        assert_eq!(core.incognito_keeper_id().as_deref(), Some("p_one"));

        let rt2 = core.tabs.get_mut("p_two").unwrap();
        rt2.label = Some("w2".into());
        rt2.state = "warm".into();
        rt2.accessed_at = 9_000;
        assert!(!core.is_last_loaded_incognito("p_one"));
        assert_eq!(core.incognito_keeper_id().as_deref(), Some("p_two"));
    }

    #[test]
    fn closed_incognito_tab_tombstone_covers_late_callbacks() {
        let mut core = incognito_core();
        if let Some(session) = core.incognito.as_mut() {
            session.downloads.push(DownloadView {
                id: -2,
                url: "https://example.com/late.bin".into(),
                filename: "late.bin".into(),
                path: "/tmp/late.bin".into(),
                state: "downloading".into(),
                created_at: 4_000,
                risk: String::new(),
                risk_reason: String::new(),
            });
            session.download_tabs.insert(-2, "p_one".into());
        }
        core.remember_closed_incognito_tab("p_one");
        assert!(core.was_closed_incognito_tab("p_one"));
        assert!(core
            .closed_incognito_downloads
            .iter()
            .any(|(tid, url)| tid == "p_one" && url == "https://example.com/late.bin"));
    }

    #[test]
    fn forget_tab_ephemera_drops_pending_prompt_ctx_and_grants() {
        let mut core = incognito_core();
        core.pending_perms.insert(
            "pm1".into(),
            super::PendingPerm {
                tab_id: "p_one".into(),
                page_req_id: "r1".into(),
                origin: "https://example.com".into(),
                kind: "camera".into(),
                incognito: true,
            },
        );
        core.pending_ctx = Some(super::PageCtx {
            tab_id: "p_one".into(),
            link: "https://example.com/private".into(),
            img: String::new(),
            has_sel: false,
        });
        core.perm_grants
            .entry("w1".into())
            .or_default()
            .insert("camera".into());
        let tokens = core.forget_tab_ephemera(&["p_one".to_string()], &["w1".to_string()]);
        assert_eq!(tokens, vec!["pm1".to_string()]);
        assert!(core.pending_perms.is_empty());
        assert!(core.pending_ctx.is_none());
        assert!(!core.perm_grants.contains_key("w1"));
    }

    #[test]
    fn download_risk_classifies_executables_and_scripts() {
        assert_eq!(download_risk("setup.exe", "https://a.com/setup.exe").0, "high");
        assert_eq!(download_risk("run.PS1", "https://a.com/run.ps1").0, "high");
        assert_eq!(download_risk("Tool.dmg", "https://a.com/Tool.dmg").0, "high");
        assert_eq!(download_risk("app.jar", "https://a.com/shell.jar").0, "high");
    }

    #[test]
    fn download_risk_flags_disguise_and_caution_cases() {
        let (level, reason) = download_risk("invoice.pdf.exe", "https://a.com/x");
        assert_eq!(level, "high");
        assert!(reason.contains("双扩展名"), "{reason}");

        let (level, reason) = download_risk("report.docm", "https://a.com/x");
        assert_eq!(level, "caution");
        assert!(reason.contains("宏"), "{reason}");

        let (level, reason) = download_risk("manual.pdf", "http://a.com/manual.pdf");
        assert_eq!(level, "caution");
        assert!(reason.contains("未加密"), "{reason}");
    }

    #[test]
    fn download_risk_is_silent_for_plain_files() {
        assert_eq!(download_risk("manual.pdf", "https://a.com/manual.pdf"), ("", String::new()));
        assert_eq!(download_risk("archive.zip", "https://a.com/archive.zip"), ("", String::new()));
    }

    #[test]
    fn download_risk_covers_more_extensions_and_http() {
        for name in ["a.msi", "a.bat", "a.cmd", "a.ps1", "a.vbs", "a.sh", "a.dmg", "a.pkg", "a.jar", "a.js"] {
            assert_eq!(download_risk(name, "https://a.com/x").0, "high", "{name}");
        }
        let (level, reason) = download_risk("archive.zip", "http://a.com/archive.zip");
        assert_eq!(level, "caution");
        assert!(reason.contains("HTTP"), "{reason}");

        let (level, reason) = download_risk("slides.pptm", "https://a.com/slides.pptm");
        assert_eq!(level, "caution");
        assert!(reason.contains("宏"), "{reason}");

        let (level, reason) = download_risk("setup.EXE", "http://a.com/setup.exe");
        assert_eq!(level, "high");
        assert!(reason.contains("未加密"), "{reason}");

        assert_eq!(download_risk("readme", "https://a.com/readme"), ("", String::new()));
        assert_eq!(download_risk("", "https://a.com/"), ("", String::new()));
    }

    #[test]
    fn zoom_helpers_apply_font_tier_scale() {
        assert!((effective_page_zoom(1.0, 1.0) - 1.0).abs() < 1e-9);
        assert!((effective_page_zoom(1.25, 1.125) - 1.40625).abs() < 1e-9);
        assert_eq!(effective_page_zoom(10.0, 1.0), 3.0);
        assert_eq!(effective_page_zoom(0.1, 1.0), 0.5);
        assert!((zoom_nudge(1.0) - 1.001).abs() < 1e-9);
        assert!((zoom_nudge(3.0) - 2.999).abs() < 1e-9);
        assert!((shell_effective_zoom("standard") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn min_window_width_stays_at_window_min_for_all_tiers() {
        // With the 16px shell base, even the largest tier needs only 700 * 1.25 = 875 CSS px.
        for tier in ["small", "standard", "large", "larger"] {
            assert_eq!(min_window_width(tier), WINDOW_MIN_W);
        }
    }

    #[test]
    fn sanitize_filename_strips_unsafe_characters() {
        assert_eq!(sanitize_filename("report.pdf"), "report.pdf");
        assert_eq!(sanitize_filename("a/b\\c:d*e?f\"g<h>i|j"), "a_b_c_d_e_f_g_h_i_j");
        assert_eq!(sanitize_filename("  ...  "), "download");
        assert_eq!(sanitize_filename(""), "download");
        assert_eq!(sanitize_filename(&"x".repeat(200)).len(), 120);
    }

    #[test]
    fn transfer_rate_smooths_samples_and_decays_when_stalled() {
        let mut rate = TransferRate::default();
        // First sample seeds the estimate from bytes over the interval.
        assert_eq!(rate.sample(0.25, 1_000), 4_000);
        // Steady transfer keeps the estimate.
        assert_eq!(rate.sample(0.25, 2_000), 4_000);
        // A stalled tick decays the estimate instead of snapping to zero.
        assert_eq!(rate.sample(0.25, 2_000), 2_400);
        // Zero elapsed time never produces a bogus spike.
        assert_eq!(rate.sample(0.0, 3_000), 2_400);
    }

    #[test]
    fn unique_path_avoids_overwriting_existing_files() {
        let dir = std::env::temp_dir().join(format!("pinea-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_path(&dir, "a.txt"), dir.join("a.txt"));
        std::fs::write(dir.join("a.txt"), b"1").unwrap();
        assert_eq!(unique_path(&dir, "a.txt"), dir.join("a (1).txt"));
        std::fs::write(dir.join("a (1).txt"), b"1").unwrap();
        assert_eq!(unique_path(&dir, "a.txt"), dir.join("a (2).txt"));
        assert_eq!(unique_path(&dir, "noext"), dir.join("noext"));
        std::fs::write(dir.join("noext"), b"1").unwrap();
        assert_eq!(unique_path(&dir, "noext"), dir.join("noext (1)"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
