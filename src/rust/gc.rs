use crate::browser::{emit_state, make_cold, Core, Runtime};
use crate::db::*;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use crate::shell::Shell;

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
/// by Pinea are attributed to it. macOS XPC services are parented to launchd,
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
    //    process is a descendant of the shell, and a name-based diff would also
    //    sweep in other apps' WebView2/WebKit processes started after Pinea.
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
    if rt.incognito {
        // Windows only: the keeper webview holds the InPrivate profile for
        // the session; cold-storing it would clear the login state.
        if cfg!(target_os = "windows") && core.incognito_keeper_id().as_deref() == Some(id) {
            return Some("无痕会话保活".into());
        }
        if whitelist_match(&rt.current_url, wl) {
            return Some("白名单站点".into());
        }
    } else if let Some(n) = get_node(&core.db, id) {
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
        let node = if rt.incognito { None } else { get_node(&core.db, id) };
        // From a normal workspace the budget panel accounts for incognito
        // tabs by count/state only: no title, no domain.
        let mask_incognito = rt.incognito && !core.in_incognito();
        let title = if mask_incognito {
            "无痕标签".to_string()
        } else if rt.incognito {
            if rt.title.is_empty() {
                domain_of(&rt.current_url)
            } else {
                rt.title.clone()
            }
        } else {
            node.as_ref()
                .map(|n| {
                    if n.title.is_empty() {
                        domain_of(&n.url)
                    } else {
                        n.title.clone()
                    }
                })
                .unwrap_or_default()
        };
        let url = if mask_incognito {
            String::new()
        } else if rt.incognito {
            rt.current_url.clone()
        } else {
            node.as_ref().map(|n| n.url.clone()).unwrap_or_default()
        };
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
            incognito: rt.incognito,
        });
    }
    // active first, then most recently used
    loaded_tabs.sort_by(|a, b| b.is_active.cmp(&a.is_active));

    let cold_db: usize = core
        .db
        .query_row(
            "SELECT COUNT(*) FROM nodes WHERE state = 'cold' AND kind != 'folder'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let cold = cold_db
        + core
            .tabs
            .values()
            .filter(|rt| rt.incognito && rt.state == "cold")
            .count();
    let archived: usize = core
        .db
        .query_row(
            "SELECT COUNT(*) FROM nodes WHERE state = 'archived' AND kind != 'folder'",
            [],
            |r| r.get(0),
        )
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

fn eval_probe(shell: &Shell, label: &str) -> Option<serde_json::Value> {
    let raw = shell.eval_sync(
        label,
        "window.__qz && window.__qz.probe ? window.__qz.probe() : ''",
        Duration::from_millis(350),
    )?;
    let v: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    if let serde_json::Value::String(inner) = v {
        serde_json::from_str(&inner).ok()
    } else {
        Some(v)
    }
}

pub fn spawn_gc(shell: Shell) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(4));
        gc_tick(&shell);
    });
}

fn gc_tick(shell: &Shell) {
    // 0) history retention sweep (throttled; keeps the table bounded)
    let prune_days = {
        let st = shell.state();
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
        let st = shell.state();
        let core = st.0.lock().unwrap();
        prune_history(&core.db, days);
    }

    // 1) refresh memory stats
    let mem = memory_stats();

    // 2) probe hidden tabs for media / dirty input / scroll position
    let probes: Vec<(String, String, i64)> = {
        let st = shell.state();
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
        if let Some(v) = eval_probe(shell, &label) {
            let st = shell.state();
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
        let st = shell.state();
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
                if !core.is_incognito_tab(id) {
                    let _ = core.db.execute(
                        "UPDATE nodes SET state = 'warm' WHERE id = ?1",
                        rusqlite::params![id],
                    );
                }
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
            if ws != crate::browser::INCOGNITO_WS {
                let _ = set_setting(&core.db, "last_active", &format!("{}|", ws));
            }
        }

        // auto-archive cold nodes older than 7 days
        let cutoff = now - 7 * 24 * 3600 * 1000;
        let stale: Vec<(String, String, bool)> = {
            let mut stmt = core
                .db
                .prepare("SELECT id, workspace_id, retained FROM nodes WHERE state = 'cold' AND accessed_at < ?1")
                .unwrap();
            let rows = stmt
                .query_map(rusqlite::params![cutoff], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0))
                })
                .unwrap();
            rows.filter_map(|r| r.ok()).collect()
        };
        for (nid, ws, retained) in stale {
            let target = if retained {
                bookmarks_group_id(&core.db, &ws)
            } else {
                None
            }
            .or_else(|| archive_group_id(&core.db, &ws));
            if let Some(target) = target {
                let _ = core.db.execute(
                    "UPDATE nodes SET state = 'archived', archived_at = ?1, group_id = ?2, pinned = 0, parent_id = NULL WHERE id = ?3",
                    rusqlite::params![now, target, nid],
                );
                core.tabs.remove(&nid);
                changed = true;
            }
        }
    }

    if !to_cold.is_empty() {
        for id in &to_cold {
            make_cold(shell, id);
        }
    } else if changed {
        emit_state(shell);
    }

    // 4) push budget snapshot
    let budget = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        build_budget(&core)
    };
    shell.emit("budget", budget);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn seeded_core() -> (Core, String) {
        let conn = open(std::path::Path::new(":memory:")).unwrap();
        let core = Core::new(conn);
        let ws = core.workspace.clone();
        let gid = inbox_group_id(&core.db, &ws).unwrap();
        for (id, url, state) in [
            ("t1", "https://example.com/a", "live"),
            ("t2", "https://sub.example.com/b", "warm"),
            ("t3", "https://cold.example.com/c", "cold"),
            ("t4", "https://old.example.com/d", "archived"),
        ] {
            core.db
                .execute(
                    "INSERT INTO nodes (id, workspace_id, group_id, url, norm_url, title, state, created_at, accessed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?4, ?6, 1, 1)",
                    params![id, ws, gid, url, normalize_url(url), state],
                )
                .unwrap();
        }
        (core, ws)
    }

    fn rt_for(core: &Core, id: &str, state: &str, label: Option<&str>) -> Runtime {
        let mut rt = Runtime::from_node(&get_node(&core.db, id).unwrap());
        rt.label = label.map(str::to_string);
        rt.state = state.to_string();
        rt
    }

    #[test]
    fn whitelist_match_matches_host_and_subdomains_only() {
        let wl = vec!["github.com".to_string()];
        assert!(whitelist_match("https://github.com/a", &wl));
        assert!(whitelist_match("https://gist.github.com/a", &wl));
        assert!(!whitelist_match("https://notgithub.com/a", &wl));
        assert!(!whitelist_match("https://github.com.evil.example/a", &wl));
        assert!(!whitelist_match("about:blank", &wl));
        assert!(!whitelist_match("https://github.com/", &[]));

        let docs = vec!["docs.example.com".to_string()];
        assert!(whitelist_match("https://docs.example.com/", &docs));
        assert!(!whitelist_match("https://example.com/", &docs));
    }

    #[test]
    fn root_reason_flags_active_pinned_whitelist_and_activity() {
        let (core, _ws) = seeded_core();
        let mut rt = rt_for(&core, "t1", "live", Some("w1"));

        assert_eq!(
            root_reason(&core, "t1", &rt, Some("t1"), &[]).as_deref(),
            Some("当前标签")
        );
        assert!(root_reason(&core, "t1", &rt, None, &[]).is_none());

        let wl = vec!["example.com".to_string()];
        assert_eq!(
            root_reason(&core, "t1", &rt, None, &wl).as_deref(),
            Some("白名单站点")
        );
        assert_eq!(
            root_reason(&core, "t2", &rt, None, &wl).as_deref(),
            Some("白名单站点")
        );

        // Pinned wins over whitelist and live media.
        core.db
            .execute("UPDATE nodes SET pinned = 1 WHERE id = 't1'", [])
            .unwrap();
        rt.media = true;
        assert_eq!(
            root_reason(&core, "t1", &rt, None, &wl).as_deref(),
            Some("固定标签")
        );

        let mut rt2 = rt_for(&core, "t2", "warm", Some("w2"));
        rt2.media = true;
        assert_eq!(
            root_reason(&core, "t2", &rt2, None, &[]).as_deref(),
            Some("播放音视频")
        );
        rt2.dirty = true;
        assert_eq!(
            root_reason(&core, "t2", &rt2, None, &[]).as_deref(),
            Some("播放音视频")
        );
        rt2.media = false;
        assert_eq!(
            root_reason(&core, "t2", &rt2, None, &[]).as_deref(),
            Some("有未提交输入")
        );
        rt2.dirty = false;
        rt2.downloading = true;
        assert_eq!(
            root_reason(&core, "t2", &rt2, None, &[]).as_deref(),
            Some("下载中")
        );
        rt2.downloading = false;
        assert!(root_reason(&core, "t2", &rt2, None, &[]).is_none());
    }

    #[test]
    fn build_budget_counts_states_and_loaded_tabs() {
        let (mut core, ws) = seeded_core();
        let r1 = rt_for(&core, "t1", "live", Some("w1"));
        let r2 = rt_for(&core, "t2", "warm", Some("w2"));
        let r3 = rt_for(&core, "t3", "cold", None);
        core.tabs.insert("t1".into(), r1);
        core.tabs.insert("t2".into(), r2);
        core.tabs.insert("t3".into(), r3);
        core.active.insert(ws.clone(), Some("t1".into()));
        core.mem_budget_mb = 3072.0;
        core.mem.total_mb = 512.0;

        let b = build_budget(&core);
        assert_eq!(b.loaded, 2);
        assert_eq!(b.live, 1);
        assert_eq!(b.warm, 1);
        assert_eq!(b.cold, 1);
        assert_eq!(b.archived, 1);
        assert_eq!(b.cap, 7);
        assert_eq!(b.memory_budget_mb, 3072.0);
        assert_eq!(b.loaded_tabs.len(), 2);
        assert_eq!(b.loaded_tabs[0].id, "t1");
        assert!(b.loaded_tabs[0].is_active);
        assert_eq!(b.loaded_tabs[0].root_reason.as_deref(), Some("当前标签"));
        assert_eq!(b.loaded_tabs[1].id, "t2");
        assert_eq!(b.loaded_tabs[1].state, "warm");
        assert!(!b.loaded_tabs[1].is_active);
        assert!(b.loaded_tabs[1].root_reason.is_none());
    }

    #[test]
    fn build_budget_masks_incognito_tabs_from_normal_workspace() {
        let (mut core, _ws) = seeded_core();
        core.ensure_incognito();
        let mut rt = Runtime::incognito("https://secret.example/private", None, 1_000);
        rt.title = "Secret Title".into();
        rt.state = "warm".into();
        rt.label = Some("wp".into());
        rt.accessed_at = 2_000;
        core.tabs.insert("p_one".into(), rt);
        core.mem_budget_mb = 3072.0;

        // Normal workspace: accounted by state only, no title/domain.
        let b = build_budget(&core);
        let row = b.loaded_tabs.iter().find(|t| t.id == "p_one").unwrap();
        assert!(row.incognito);
        assert_eq!(row.title, "无痕标签");
        assert_eq!(row.domain, "");

        // Inside incognito the same row is fully visible.
        core.workspace = crate::browser::INCOGNITO_WS.to_string();
        let b = build_budget(&core);
        let row = b.loaded_tabs.iter().find(|t| t.id == "p_one").unwrap();
        assert_eq!(row.title, "Secret Title");
        assert_eq!(row.domain, "secret.example");
        if cfg!(target_os = "windows") {
            assert_eq!(row.root_reason.as_deref(), Some("无痕会话保活"));
        }
    }
}
