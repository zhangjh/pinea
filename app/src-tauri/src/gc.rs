use crate::browser::{emit_state, make_cold, AppState, Core, Runtime};
use crate::db::*;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tauri::{AppHandle, Emitter, Manager};

const ENGINE_NAMES: [&str; 5] = [
    "WebContent",
    "Networking",
    "GPU",
    "msedgewebview2",
    "WebKitWebProcess",
];

fn is_engine_name(name: &str) -> bool {
    ENGINE_NAMES.iter().any(|n| name.contains(n))
}

/// Renderer processes back individual webviews: one for the shell UI and one
/// per loaded tab (plus any cross-site subframes).
fn is_renderer_process(p: &sysinfo::Process) -> bool {
    let name = p.name().to_string_lossy();
    if name.contains("WebContent") || name.contains("WebKitWebProcess") {
        return true;
    }
    p.cmd()
        .iter()
        .any(|a| a.to_string_lossy() == "--type=renderer")
}

fn baseline() -> &'static Mutex<HashSet<Pid>> {
    static B: OnceLock<Mutex<HashSet<Pid>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(HashSet::new()))
}

fn sys_mutex() -> &'static Mutex<System> {
    static S: OnceLock<Mutex<System>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(System::new()))
}

/// Snapshot engine pids before any webview exists so only processes spawned
/// by Qizhi are attributed to it. macOS XPC services are parented to launchd,
/// so a parent-chain walk alone cannot see them.
pub fn capture_baseline() {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut set = HashSet::new();
    for (pid, p) in sys.processes() {
        if p.thread_kind().is_none() && is_engine_name(&p.name().to_string_lossy()) {
            set.insert(*pid);
        }
    }
    *baseline().lock().unwrap() = set;
}

pub fn memory_stats() -> MemStats {
    let mut sys = sys_mutex().lock().unwrap();
    // `refresh_processes` does not request cmd line; renderer detection needs it.
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::new()
            .with_memory()
            .with_cpu()
            .with_disk_usage()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet),
    );
    let me = Pid::from_u32(std::process::id());
    let mut picked: HashSet<Pid> = HashSet::new();
    // 1) parent-chain BFS (Windows WebView2, Linux WebKitGTK)
    let mut frontier = vec![me];
    while let Some(pid) = frontier.pop() {
        if !picked.insert(pid) {
            continue;
        }
        for (cpid, p) in sys.processes() {
            if p.thread_kind().is_none() && p.parent() == Some(pid) {
                frontier.push(*cpid);
            }
        }
    }
    // 2) baseline diff for XPC / detached engine processes (macOS only):
    //    XPC services are reparented to launchd. On Windows/Linux every engine
    //    process is a descendant of the app, and a name-based diff would also
    //    sweep in other apps' WebView2/WebKit processes started after Qizhi.
    #[cfg(target_os = "macos")]
    {
        let base = baseline().lock().unwrap();
        for (pid, p) in sys.processes() {
            if picked.contains(pid) || base.contains(pid) {
                continue;
            }
            if p.thread_kind().is_none() && is_engine_name(&p.name().to_string_lossy()) {
                picked.insert(*pid);
            }
        }
    }
    let mut total: u64 = 0;
    let mut self_bytes: u64 = 0;
    let mut cpu = 0.0f32;
    // (pid, start_time_secs, memory)
    let mut renderers: Vec<(Pid, u64, u64)> = Vec::new();
    for pid in &picked {
        if let Some(p) = sys.process(*pid) {
            total += p.memory();
            cpu += p.cpu_usage();
            if *pid == me {
                self_bytes = p.memory();
            }
            if is_renderer_process(p) {
                renderers.push((*pid, p.start_time(), p.memory()));
            }
        }
    }
    // The oldest renderer backs the shell UI (created at window startup); any
    // newer renderers belong to user-loaded tabs.
    let ui_renderer = renderers
        .iter()
        .enumerate()
        .min_by_key(|(_, (pid, start, _))| (*start, pid.as_u32()))
        .map(|(i, _)| i);
    let mut tab_proc_count = 0usize;
    let mut tab_bytes = 0u64;
    for (i, (_, _, mem)) in renderers.iter().enumerate() {
        if Some(i) != ui_renderer {
            tab_proc_count += 1;
            tab_bytes += *mem;
        }
    }
    let app_proc_count = picked.len().saturating_sub(tab_proc_count);
    let mb = |b: u64| b as f64 / 1024.0 / 1024.0;
    MemStats {
        total_mb: mb(total),
        self_mb: mb(self_bytes),
        engine_mb: mb(total.saturating_sub(self_bytes)),
        app_mb: mb(total.saturating_sub(tab_bytes)),
        tab_mb: mb(tab_bytes),
        child_count: picked.len().saturating_sub(1),
        app_proc_count,
        tab_proc_count,
        cpu_percent: cpu as f64,
    }
}

fn whitelist_match(url: &str, list: &[String]) -> bool {
    let host = domain_of(url);
    if host.is_empty() {
        return false;
    }
    list.iter().any(|d| host == *d || host.ends_with(&format!(".{}", d)))
}

pub fn root_reason(core: &Core, id: &str, rt: &Runtime, active: Option<&str>, wl: &[String]) -> Option<String> {
    if active == Some(id) {
        return Some("当前标签".into());
    }
    if let Some(n) = get_node(&core.db, id) {
        if n.pinned {
            return Some("固定标签".into());
        }
        if whitelist_match(&n.url, wl) {
            return Some("白名单站点".into());
        }
    }
    if rt.media {
        return Some("播放音视频".into());
    }
    if rt.dirty {
        return Some("有未提交输入".into());
    }
    if rt.downloading {
        return Some("下载中".into());
    }
    None
}

pub fn build_budget(core: &Core) -> BudgetView {
    let settings = load_settings(&core.db);
    let now = now_ms();
    let active = core.active_id();
    let wl = &settings.whitelist;

    let mut live = 0usize;
    let mut warm = 0usize;
    let mut loaded_tabs = Vec::new();
    for (id, rt) in core.tabs.iter() {
        if rt.label.is_none() {
            continue;
        }
        if rt.state == "warm" {
            warm += 1;
        } else {
            live += 1;
        }
        let node = get_node(&core.db, id);
        let title = node
            .as_ref()
            .map(|n| {
                if n.title.is_empty() {
                    domain_of(&n.url)
                } else {
                    n.title.clone()
                }
            })
            .unwrap_or_default();
        let url = node.as_ref().map(|n| n.url.clone()).unwrap_or_default();
        let idle_secs = rt
            .hidden_since
            .map(|t| ((now - t) / 1000).max(0))
            .unwrap_or(0);
        let reason = root_reason(core, id, rt, active.as_deref(), wl);
        loaded_tabs.push(LoadedTabView {
            id: id.clone(),
            title,
            domain: domain_of(&url),
            state: rt.state.clone(),
            idle_secs,
            root: reason.is_some(),
            root_reason: reason,
            is_active: active.as_deref() == Some(id.as_str()),
        });
    }
    // active first, then most recently used
    loaded_tabs.sort_by(|a, b| b.is_active.cmp(&a.is_active));

    let cold: usize = core
        .db
        .query_row("SELECT COUNT(*) FROM nodes WHERE state = 'cold'", [], |r| r.get(0))
        .unwrap_or(0);
    let archived: usize = core
        .db
        .query_row("SELECT COUNT(*) FROM nodes WHERE state = 'archived'", [], |r| r.get(0))
        .unwrap_or(0);

    let memory_budget_mb = if core.mem_budget_mb > 0.0 {
        core.mem_budget_mb
    } else {
        let mut sys = sys_mutex().lock().unwrap();
        sys.refresh_memory();
        (sys.total_memory() as f64 / 1024.0 / 1024.0 * 0.25).min(3072.0)
    };

    BudgetView {
        total_mb: core.mem.total_mb,
        self_mb: core.mem.self_mb,
        engine_mb: core.mem.engine_mb,
        app_mb: core.mem.app_mb,
        tab_mb: core.mem.tab_mb,
        child_count: core.mem.child_count,
        app_proc_count: core.mem.app_proc_count,
        tab_proc_count: core.mem.tab_proc_count,
        cpu_percent: core.mem.cpu_percent,
        memory_budget_mb,
        loaded: live + warm,
        live,
        warm,
        cold,
        archived,
        cap: settings.loaded_cap,
        warm_min: settings.warm_min,
        cold_min: settings.cold_min,
        cache_quota_mb: settings.cache_quota_mb,
        reclaim_lag: cfg!(target_os = "macos"),
        loaded_tabs,
    }
}

fn eval_probe(app: &AppHandle, label: &str) -> Option<serde_json::Value> {
    let window = app.get_window("main")?;
    let wv = window.get_webview(label)?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    wv.eval_with_callback(
        "window.__qz && window.__qz.probe ? window.__qz.probe() : ''",
        move |v| {
            let _ = tx.send(v);
        },
    )
    .ok()?;
    let raw = rx.recv_timeout(Duration::from_millis(350)).ok()?;
    let v: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    if let serde_json::Value::String(inner) = v {
        serde_json::from_str(&inner).ok()
    } else {
        Some(v)
    }
}

pub fn spawn_gc(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(4));
        gc_tick(&app);
    });
}

fn gc_tick(app: &AppHandle) {
    // 0) history retention sweep (throttled; keeps the table bounded)
    let prune_days = {
        let st = app.state::<AppState>();
        let mut core = st.0.lock().unwrap();
        let now = now_ms();
        if now - core.last_history_prune > 6 * 3600 * 1000 {
            core.last_history_prune = now;
            Some(load_settings(&core.db).history_days)
        } else {
            None
        }
    };
    if let Some(days) = prune_days {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        prune_history(&core.db, days);
    }

    // 1) refresh memory stats
    let mem = memory_stats();

    // 2) probe hidden tabs for media / dirty input / scroll position
    let probes: Vec<(String, String, i64)> = {
        let st = app.state::<AppState>();
        let mut core = st.0.lock().unwrap();
        core.mem = mem;
        if core.mem_budget_mb <= 0.0 {
            let mut sys = sys_mutex().lock().unwrap();
            sys.refresh_memory();
            core.mem_budget_mb = (sys.total_memory() as f64 / 1024.0 / 1024.0 * 0.25).min(3072.0);
        }
        let now = now_ms();
        core.tabs
            .iter()
            .filter(|(_, rt)| {
                rt.label.is_some()
                    && rt.hidden_since.map(|t| now - t >= 12_000).unwrap_or(false)
            })
            .map(|(id, rt)| {
                (
                    id.clone(),
                    rt.label.clone().unwrap(),
                    rt.hidden_since.unwrap_or(now),
                )
            })
            .collect()
    };
    for (id, label, hidden_since) in probes {
        if let Some(v) = eval_probe(app, &label) {
            let st = app.state::<AppState>();
            let mut core = st.0.lock().unwrap();
            if let Some(rt) = core.tabs.get_mut(&id) {
                // ignore if tab was re-activated while probing
                if rt.hidden_since == Some(hidden_since) {
                    rt.media = v.get("media").and_then(|x| x.as_bool()).unwrap_or(false);
                    rt.dirty = v.get("dirty").and_then(|x| x.as_bool()).unwrap_or(false);
                    if let Some(sy) = v.get("scrollY").and_then(|x| x.as_i64()) {
                        rt.scroll_y = sy;
                    }
                }
            }
        }
    }

    // 3) decide transitions
    let mut to_cold: Vec<String> = Vec::new();
    let mut changed = false;
    {
        let st = app.state::<AppState>();
        let mut core = st.0.lock().unwrap();
        let settings = load_settings(&core.db);
        let now = now_ms();
        let active = core.active_id();
        // Clear a stale loading flag if a navigation never reports Finished.
        for rt in core.tabs.values_mut() {
            if rt.loading && rt.load_started_at > 0 && now - rt.load_started_at > 30_000 {
                rt.loading = false;
                rt.load_started_at = 0;
                changed = true;
            }
        }
        let wl = settings.whitelist.clone();
        let warm_ms = settings.warm_min as i64 * 60_000;
        let cold_ms = settings.cold_min as i64 * 60_000;

        let loaded_ids: Vec<String> = core
            .tabs
            .iter()
            .filter(|(_, rt)| rt.label.is_some())
            .map(|(id, _)| id.clone())
            .collect();

        for id in &loaded_ids {
            if active.as_deref() == Some(id.as_str()) {
                continue;
            }
            {
                let rt = core.tabs.get_mut(id).unwrap();
                if rt.hidden_since.is_none() {
                    rt.hidden_since = Some(now);
                }
            }
            let (state_now, idle, root) = {
                let rt = core.tabs.get(id).unwrap();
                let idle = now - rt.hidden_since.unwrap_or(now);
                let root = root_reason(&core, id, rt, active.as_deref(), &wl).is_some();
                (rt.state.clone(), idle, root)
            };
            let mut warmed_now = false;
            if state_now == "live" && idle >= warm_ms {
                if let Some(rt) = core.tabs.get_mut(id) {
                    rt.state = "warm".into();
                }
                let _ = core
                    .db
                    .execute("UPDATE nodes SET state = 'warm' WHERE id = ?1", rusqlite::params![id]);
                warmed_now = true;
                changed = true;
            }
            if (state_now == "warm" || warmed_now) && idle >= cold_ms && !root {
                to_cold.push(id.clone());
            }
        }

        // hard cap on loaded tabs (live + warm)
        let cap = settings.loaded_cap as usize;
        let mut remaining = loaded_ids.len();
        if remaining > cap {
            let mut candidates: Vec<(i64, String)> = loaded_ids
                .iter()
                .filter(|id| {
                    active.as_deref() != Some(id.as_str())
                        && !to_cold.contains(id)
                        && core
                            .tabs
                            .get(*id)
                            .map(|rt| {
                                root_reason(&core, id, rt, active.as_deref(), &wl).is_none()
                            })
                            .unwrap_or(false)
                })
                .map(|id| {
                    (
                        core.tabs
                            .get(id)
                            .and_then(|rt| rt.hidden_since)
                            .unwrap_or(now),
                        id.clone(),
                    )
                })
                .collect();
            candidates.sort_by_key(|(t, _)| *t);
            for (_, id) in candidates {
                if remaining <= cap {
                    break;
                }
                to_cold.push(id);
                remaining -= 1;
            }
        }

        // clear workspace active pointers pointing at tabs about to be cold
        let mut cleared_ws: Vec<String> = Vec::new();
        for (ws, act) in core.active.iter_mut() {
            if let Some(a) = act.clone() {
                if to_cold.contains(&a) {
                    *act = None;
                    cleared_ws.push(ws.clone());
                }
            }
        }
        for ws in cleared_ws {
            let _ = set_setting(&core.db, "last_active", &format!("{}|", ws));
        }

        // auto-archive cold nodes older than 7 days
        let cutoff = now - 7 * 24 * 3600 * 1000;
        let stale: Vec<(String, String)> = {
            let mut stmt = core
                .db
                .prepare("SELECT id, workspace_id FROM nodes WHERE state = 'cold' AND accessed_at < ?1")
                .unwrap();
            let rows = stmt
                .query_map(rusqlite::params![cutoff], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            rows.filter_map(|r| r.ok()).collect()
        };
        for (nid, ws) in stale {
            if let Some(arch) = archive_group_id(&core.db, &ws) {
                let _ = core.db.execute(
                    "UPDATE nodes SET state = 'archived', archived_at = ?1, group_id = ?2, pinned = 0, parent_id = NULL WHERE id = ?3",
                    rusqlite::params![now, arch, nid],
                );
                core.tabs.remove(&nid);
                changed = true;
            }
        }
    }

    if !to_cold.is_empty() {
        for id in &to_cold {
            make_cold(app, id);
        }
    } else if changed {
        emit_state(app);
    }

    // 4) push budget snapshot
    let budget = {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        build_budget(&core)
    };
    let _ = app.emit("budget", budget);
}
