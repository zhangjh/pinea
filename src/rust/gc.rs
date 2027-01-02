use crate::browser::{emit_state, make_cold, Core, Runtime, INCOGNITO_GROUP, INCOGNITO_WS};
use crate::db::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use crate::shell::Shell;

/// The warm tier only pays off where the engine can actually freeze a hidden
/// page: Windows WebView2 (`TrySuspendAsync`). macOS/Linux WebKit cannot freeze
/// a live web view, so those builds skip warm and go straight from live to cold
/// at the cold threshold (design.md 4.1/4.3).
pub const WARM_FREEZE_SUPPORTED: bool = cfg!(target_os = "windows");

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
    // Linux comm is truncated to 15 chars: "WebKitWebProces".
    if name.contains("WebContent") || name.contains("WebKitWebProces") {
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

/// Proportional/private resident bytes for one process.
///
/// Summing RSS across the process tree double-counts shared pages (engine
/// DLLs/frameworks mapped into every renderer), which inflated the budget
/// panel to ~1.7x the real footprint in the 2026-12-25 dev1 benchmark and
/// made the memory-budget trigger fire earlier than designed. Each platform
/// has a resident measure that does not double-count:
/// - Linux: `Pss` from `/proc/<pid>/smaps_rollup` (shared pages split
///   proportionally, so the tree sum is the true total).
/// - Windows: private working set via `NtQueryInformationProcess`
///   (`ProcessVmCounters`, `VM_COUNTERS_EX2`) — the Task Manager "Memory"
///   column (and what psutil reports as USS).
/// - macOS: `ri_phys_footprint` via `proc_pid_rusage` — the Activity Monitor
///   "Memory" column.
/// Falls back to RSS (`rss_fallback`) when the platform call fails, so the
/// panel degrades to the old estimate instead of reading zero.
fn private_memory_bytes(pid: u32, rss_fallback: u64) -> u64 {
    platform_private_memory(pid, rss_fallback).unwrap_or(rss_fallback)
}

/// Parse the `Pss:` line (kB) out of `smaps_rollup` content.
#[cfg(any(target_os = "linux", test))]
fn parse_pss_kb(rollup: &str) -> Option<u64> {
    rollup.lines().find_map(|line| {
        let rest = line.strip_prefix("Pss:")?;
        rest.split_whitespace().next()?.parse::<u64>().ok()
    })
}

#[cfg(target_os = "linux")]
fn platform_private_memory(pid: u32, _rss_fallback: u64) -> Option<u64> {
    let rollup = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    parse_pss_kb(&rollup).map(|kb| kb * 1024)
}

#[cfg(target_os = "macos")]
fn platform_private_memory(pid: u32, _rss_fallback: u64) -> Option<u64> {
    use std::ffi::c_void;
    extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut c_void) -> i32;
    }
    // rusage_info_v4 (RUSAGE_INFO_V4 = 4): ri_uuid[16] followed by u64 fields
    // ri_user_time, ri_system_time, ri_pkg_idle_wkups, ri_interrupt_wkups,
    // ri_pageins, ri_wired_size, ri_resident_size, ri_phys_footprint, ...
    // so phys_footprint sits at byte offset 16 + 7*8 = 72 (u64 index 9).
    let mut buf = [0u64; 128];
    let rc = unsafe { proc_pid_rusage(pid as i32, 4, buf.as_mut_ptr() as *mut c_void) };
    if rc == 0 && buf[9] > 0 {
        Some(buf[9])
    } else {
        None
    }
}

/// Windows: private working set (Task Manager "Memory" column, the figure
/// psutil reports as USS), read in one call from
/// `NtQueryInformationProcess(ProcessVmCounters)` using the
/// `VM_COUNTERS_EX2` layout.
///
/// The earlier `QueryWorkingSetEx` version zeroed every entry's address;
/// that API expects the caller to enumerate page addresses and fill them in,
/// so it always failed and the caller silently fell back to summed RSS —
/// double-counting shared engine pages and reporting 2-3x the real footprint
/// (2026-12-28 Windows bench: 0-tab panel 491MB vs 158MB USS). EX2's
/// `PrivateWorkingSetSize` (Windows 10 1703+) is O(1) per process, unlike
/// walking every committed range with `VirtualQueryEx` + `QueryWorkingSetEx`.
/// Returns None if the OS does not fill the EX2 tail, so the caller keeps its
/// RSS fallback on older builds.
#[cfg(windows)]
fn platform_private_memory(pid: u32, _rss_fallback: u64) -> Option<u64> {
    use std::ffi::c_void;
    #[repr(C)]
    struct VmCountersEx2 {
        peak_virtual_size: usize,
        virtual_size: usize,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
        private_working_set_size: usize,
        #[allow(dead_code)]
        shared_working_set_size: usize,
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(
            process: *mut c_void,
            class: i32,
            info: *mut c_void,
            len: u32,
            ret_len: *mut u32,
        ) -> i32;
    }
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const PROCESS_VM_READ: u32 = 0x0010;
    const PROCESS_VM_COUNTERS_CLASS: i32 = 3;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut counters = std::mem::MaybeUninit::<VmCountersEx2>::zeroed();
        let rc = NtQueryInformationProcess(
            handle,
            PROCESS_VM_COUNTERS_CLASS,
            counters.as_mut_ptr() as *mut c_void,
            std::mem::size_of::<VmCountersEx2>() as u32,
            std::ptr::null_mut(),
        );
        CloseHandle(handle);
        if rc < 0 {
            return None;
        }
        let counters = counters.assume_init();
        if counters.private_working_set_size > 0 {
            Some(counters.private_working_set_size as u64)
        } else {
            None
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn platform_private_memory(_pid: u32, _rss_fallback: u64) -> Option<u64> {
    None
}

/// Pinea 归属的进程集合：外壳的整棵子孙树（Windows WebView2 / Linux
/// WebKitGTK 都挂在 shell 下），加 macOS 上的基线差分（XPC 服务被 reparent
/// 到 launchd，父链走不到它们）。只依赖进程列表与 parent，不需要重字段。
fn pick_engine_pids(sys: &System) -> HashSet<Pid> {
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
    picked
}

pub fn memory_stats() -> MemStats {
    let mut sys = sys_mutex().lock().unwrap();
    // 第一遍只要进程列表与 parent（所有字段关闭）：Windows 上 memory/cpu/
    // disk_usage/cmd 每项都是逐进程的系统调用（GetProcessTimes、GetSystemTimes、
    // GetProcessIoCounters、读 PEB），对整机数百个进程每 4 秒做一遍是 2026-12-28
    // Windows 基准里主进程闲置 CPU >1% 的主要来源。这里先只做列表刷新，再用
    // 下面的第二遍只对自家进程树取重字段。
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new());
    let picked = pick_engine_pids(&sys);
    // 第二遍：只有自家进程树（约 10–20 个）付重字段的代价。cmd line 用于
    // 区分渲染进程，取一次即可（OnlyIfNotSet）；exe/disk_usage 无人读取。
    let tree: Vec<Pid> = picked.iter().copied().collect();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&tree),
        false,
        ProcessRefreshKind::new()
            .with_memory()
            .with_cpu()
            .with_cmd(UpdateKind::OnlyIfNotSet),
    );
    let me = Pid::from_u32(std::process::id());
    let mut total: u64 = 0;
    let mut self_bytes: u64 = 0;
    let mut cpu = 0.0f32;
    // (pid, start_time_secs, memory)
    let mut renderers: Vec<(Pid, u64, u64)> = Vec::new();
    for pid in &picked {
        if let Some(p) = sys.process(*pid) {
            // Private/proportional resident bytes, not RSS: summing RSS
            // double-counts shared engine pages in every renderer.
            let mem = private_memory_bytes(pid.as_u32(), p.memory());
            total += mem;
            cpu += p.cpu_usage();
            if *pid == me {
                self_bytes = mem;
            }
            if is_renderer_process(p) {
                renderers.push((*pid, p.start_time(), mem));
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

/// Protection window after a tab is rebuilt from its cold descriptor, so the
/// GC cannot immediately reap the tab the user just reopened.
pub const RESTORE_GRACE_MS: i64 = 10 * 60_000;

/// Hard deadline slack past `cold_min`: protection bonuses (restore grace,
/// visit/access/reload-cost keep) may order reaps and delay the timer path,
/// but a tab hidden for `cold_min` + this slack is cold-stored regardless.
/// Without the deadline, a restored runaway page stayed loaded for the
/// whole grace + cold window (2026-12-25 benchmark: hidden 200s at an
/// accelerated cold_min=2, PSS 1877MB, loaded=5; production cold_min=15
/// would retain it ~20min). Per-tab CPU attribution is not available to
/// reap it sooner: no engine exposes a tab->renderer-pid mapping, and
/// WebKit process-pool reuse breaks creation-order pairing (observed on
/// dev1: the hottest renderer was not the most recently created tab's).
pub const COLD_DEADLINE_SLACK_MS: i64 = 60_000;

/// Whether a hidden tab is due for cold storage: effective idle past the
/// cold threshold, or raw hidden time past the hard deadline.
fn cold_due(eff_idle_ms: i64, idle_ms: i64, cold_ms: i64) -> bool {
    eff_idle_ms >= cold_ms || idle_ms >= cold_ms + COLD_DEADLINE_SLACK_MS
}

/// Minimum gap between budget-driven reaps. macOS tears down WebContent
/// asynchronously, so the measured total can still read over budget right
/// after a cold store; one tab per cooldown avoids emptying the session
/// before RSS catches up.
pub const MEM_REAP_COOLDOWN_MS: i64 = 15_000;

/// Protection discount for a tab whose host is already loaded in another tab.
/// The site stays one click away and the user is likely to continue in the
/// other copy, so this one can reach the cold threshold earlier.
pub const DUPLICATE_SITE_DISCOUNT_MS: i64 = 5 * 60_000;

/// Payment/checkout pages hold transient state (card forms, 3-D Secure
/// redirects) that a reload would lose. Heuristic on host + path; only applies
/// while the tab was used recently, so an abandoned checkout can still be
/// reaped after the flow window (see `PAYMENT_WINDOW_MS`).
fn is_payment_flow(url: &str) -> bool {
    const PAY_HOSTS: [&str; 5] = [
        "paypal.com",
        "stripe.com",
        "alipay.com",
        "paypal.me",
        "pay.weixin.qq.com",
    ];
    let host = domain_of(url);
    if PAY_HOSTS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{}", d)))
    {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or("");
    // Exact path segments only: `/payment-methods-explained` (docs) is not a
    // checkout, `/checkout/step-2` is.
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let has = |set: &[&str]| segs.iter().any(|s| set.contains(s));
    has(&["checkout", "payment", "pay"]) || (has(&["order"]) && has(&["confirm"]))
}

const PAYMENT_WINDOW_MS: i64 = 30 * 60_000;

/// Effective idle time used by the GC: raw hidden time minus a protection bonus
/// built from revisit probability (visit count + last access) and reload cost
/// (rebuilt back-stack + saved scroll position). Larger = better reap candidate.
///
/// Per-tab memory is not attributable (see design.md 4.3), so unlike the design
/// sketch the score omits a memory term; the budget panel carries that part.
pub fn effective_idle(core: &Core, id: &str, rt: &Runtime, now: i64) -> i64 {
    let idle = now - rt.hidden_since.unwrap_or(now);
    if idle <= 0 {
        return idle;
    }
    let mut keep = 0i64;
    if rt.restored_at > 0 {
        let since = now - rt.restored_at;
        if since < RESTORE_GRACE_MS {
            keep += RESTORE_GRACE_MS - since;
        }
    }
    let node = if rt.incognito { None } else { get_node(&core.db, id) };
    let (visits, accessed) = node
        .as_ref()
        .map(|n| (n.visit_count.max(1), n.accessed_at))
        .unwrap_or((1, rt.accessed_at));
    // log2 growth: 1 visit → 0, 10 → ~6.6 min, 100 → ~13.3 min (capped 15).
    let visit_bonus = ((visits as f64).log2() * 2.0 * 60_000.0) as i64;
    keep += visit_bonus.min(15 * 60_000);
    if accessed > 0 {
        let since_access = now - accessed;
        keep += if since_access <= 3600_000 {
            5 * 60_000
        } else if since_access <= 24 * 3600_000 {
            2 * 60_000
        } else {
            0
        };
    }
    // Reload cost: a rebuilt back-stack and a deep scroll position both lose
    // work that the descriptor can only approximate.
    if rt.url_seq.len() > 1 {
        keep += 3 * 60_000;
    }
    if rt.scroll_y > 0 {
        keep += 2 * 60_000;
    }
    // Duplicate site: another loaded tab already holds this host, so reaping
    // this copy keeps the site one click away. Negative protection is intended.
    if shares_loaded_site(core, id, rt) {
        keep -= DUPLICATE_SITE_DISCOUNT_MS;
    }
    idle - keep
}

fn recently_used(core: &Core, id: &str, rt: &Runtime, now: i64, window: i64) -> bool {
    let accessed = if rt.incognito {
        rt.accessed_at
    } else {
        get_node(&core.db, id)
            .map(|n| n.accessed_at)
            .unwrap_or(rt.accessed_at)
    };
    accessed > 0 && now - accessed <= window
}

/// Whether another loaded tab in the same (normal/incognito) session holds the
/// same host. Used only as a reap-score hint: the engine does not share
/// renderers between webviews, so each copy still costs a full process.
fn shares_loaded_site(core: &Core, id: &str, rt: &Runtime) -> bool {
    let host = domain_of(&rt.current_url);
    if host.is_empty() {
        return false;
    }
    core.tabs.iter().any(|(oid, ort)| {
        oid != id
            && ort.label.is_some()
            && ort.incognito == rt.incognito
            && domain_of(&ort.current_url) == host
    })
}

/// Whether the budget sweep may reap on this tick.
fn memory_reap_due(over_budget: bool, now: i64, last_reap_at: i64) -> bool {
    over_budget && now - last_reap_at >= MEM_REAP_COOLDOWN_MS
}

/// Least valuable loaded tab when the measured footprint is over the memory
/// budget. Same exemptions as the loaded cap: the active tab, GC Roots and
/// tabs already queued for cold storage stay. Unlike the cap this ignores the
/// warm/cold timers, so a heavy page can be reclaimed before it has been
/// hidden for `cold_min` minutes.
fn over_budget_candidate(
    core: &Core,
    now: i64,
    active: Option<&str>,
    wl: &[String],
    queued: &[String],
) -> Option<String> {
    core.tabs
        .iter()
        .filter(|(id, rt)| {
            rt.label.is_some()
                && active != Some(id.as_str())
                && !queued.iter().any(|q| q == *id)
                && root_reason(core, id.as_str(), rt, active, wl).is_none()
        })
        .max_by(|(ia, ra), (ib, rb)| {
            effective_idle(core, ia.as_str(), ra, now)
                .cmp(&effective_idle(core, ib.as_str(), rb, now))
                .then_with(|| ib.as_str().cmp(ia.as_str()))
        })
        .map(|(id, _)| id.clone())
}

/// Least valuable loaded tab to cold-store before activating another one.
/// Same exemptions as the cap sweep (active tab, GC Roots), plus the tab
/// being activated itself. Largest effective idle wins, so recently restored
/// tabs (inside their grace window) are reaped last.
fn cap_candidate(core: &Core, now: i64, activating: &str, wl: &[String]) -> Option<String> {
    let active = core.active_id();
    core.tabs
        .iter()
        .filter(|(id, rt)| {
            rt.label.is_some()
                && id.as_str() != activating
                && active.as_deref() != Some(id.as_str())
                && root_reason(core, id.as_str(), rt, active.as_deref(), wl).is_none()
        })
        .max_by(|(ia, ra), (ib, rb)| {
            effective_idle(core, ia.as_str(), ra, now)
                .cmp(&effective_idle(core, ib.as_str(), rb, now))
                .then_with(|| ib.as_str().cmp(ia.as_str()))
        })
        .map(|(id, _)| id.clone())
}

/// Enforce the loaded-tab cap synchronously before a cold tab's webview is
/// created. The GC tick alone cannot bound the peak: it runs every 4s and
/// the budget sweep reaps at most one tab per 15s cooldown, so activating
/// cold tabs in quick succession (2026-12-25 benchmark: 26 restores) pushed
/// the process count and footprint far past the cap before reclamation
/// caught up. Reaping here, before creation, keeps loaded <= cap at all
/// times unless every other loaded tab is a GC Root. Returns tabs reaped.
pub fn enforce_cap_before_activation(shell: &Shell, activating: &str) -> usize {
    let mut reaped = 0usize;
    // Bounded: each iteration cold-stores one tab or stops.
    for _ in 0..64 {
        let candidate = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            let settings = load_settings(&core.db);
            let loaded = core.tabs.values().filter(|rt| rt.label.is_some()).count();
            if loaded < settings.loaded_cap as usize {
                None
            } else {
                cap_candidate(&core, now_ms(), activating, &settings.whitelist)
            }
        };
        let Some(id) = candidate else { break };
        if !make_cold(shell, &id) {
            // e.g. the Windows incognito keeper: make_cold refuses, and
            // retrying would spin. Leave the cap exceeded rather than block
            // the activation the user asked for.
            break;
        }
        reaped += 1;
        // Clear workspace active pointers at the reaped tab, mirroring the
        // GC tick, so a workspace does not point at a cold tab.
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let mut cleared: Vec<String> = Vec::new();
        for (ws, act) in core.active.iter_mut() {
            if act.as_deref() == Some(id.as_str()) {
                *act = None;
                cleared.push(ws.clone());
            }
        }
        for ws in cleared {
            if ws != INCOGNITO_WS {
                let _ = set_setting(&core.db, "last_active", &format!("{ws}|"));
            }
        }
    }
    reaped
}

pub fn root_reason(core: &Core, id: &str, rt: &Runtime, active: Option<&str>, wl: &[String]) -> Option<String> {
    if active == Some(id) {
        return Some("当前标签".into());
    }
    // 任务代理正在操作的标签：模型每一步都要读快照/执行动作，被冷存会让
    // 下一步直接失败。只保护「当前工作标签」，其余任务标签照常受预算回收，
    // 切回时按冷恢复路径重建，避免任务开很多标签时把内存预算顶穿。
    if crate::agent::is_work_tab(id) {
        return Some("任务执行中".into());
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
    if rt.capture {
        return Some("会议/摄像头占用".into());
    }
    let url = if rt.incognito {
        rt.current_url.clone()
    } else {
        get_node(&core.db, id).map(|n| n.url).unwrap_or_default()
    };
    if is_payment_flow(&url) && recently_used(core, id, rt, now_ms(), PAYMENT_WINDOW_MS) {
        return Some("支付流程".into());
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

/// Group-level memory estimate. The engine never reports per-tab memory, so the
/// tab renderer total is split evenly across loaded tabs and summed per group.
/// `loaded_total` is the number of live + warm tabs the share was split over.
fn group_estimates(core: &Core, loaded_total: usize) -> Vec<GroupMemView> {
    let per_tab = if loaded_total > 0 {
        core.mem.tab_mb / loaded_total as f64
    } else {
        0.0
    };
    let mut loaded_by_group: HashMap<String, usize> = HashMap::new();
    let mut incognito_tabs = 0usize;
    let mut incognito_loaded = 0usize;
    for (id, rt) in core.tabs.iter() {
        if rt.incognito {
            incognito_tabs += 1;
            if rt.label.is_some() {
                incognito_loaded += 1;
            }
            continue;
        }
        if rt.label.is_none() {
            continue;
        }
        if let Some(n) = get_node(&core.db, id) {
            *loaded_by_group.entry(n.group_id).or_insert(0) += 1;
        }
    }

    let incognito_row = |incognito: bool| GroupMemView {
        id: if incognito { INCOGNITO_GROUP } else { INCOGNITO_WS }.into(),
        name: "无痕标签".into(),
        kind: "incognito".into(),
        tabs: incognito_tabs,
        loaded: incognito_loaded,
        est_mb: per_tab * incognito_loaded as f64,
        incognito: true,
    };

    let mut rows: Vec<GroupMemView> = Vec::new();
    if core.in_incognito() {
        rows.push(incognito_row(true));
    } else {
        let mut stmt = core
            .db
            .prepare(
                "SELECT g.id, g.name, g.kind,
                        SUM(CASE WHEN n.kind != 'folder' AND n.state != 'archived' THEN 1 ELSE 0 END)
                 FROM groups g LEFT JOIN nodes n ON n.group_id = g.id
                 WHERE g.workspace_id = ?1
                 GROUP BY g.id ORDER BY g.sort ASC, g.created_at ASC",
            )
            .unwrap();
        let groups: Vec<(String, String, String, usize)> = stmt
            .query_map(rusqlite::params![core.workspace], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get::<_, i64>(3).unwrap_or(0).max(0) as usize,
                ))
            })
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        for (id, name, kind, tabs) in groups {
            let loaded = loaded_by_group.get(&id).copied().unwrap_or(0);
            if loaded == 0 {
                continue;
            }
            rows.push(GroupMemView {
                id,
                name,
                kind,
                tabs,
                loaded,
                est_mb: per_tab * loaded as f64,
                incognito: false,
            });
        }
        // An incognito session can run while a normal workspace is shown: only
        // its share and counts surface, never tab titles (same masking as the
        // loaded-tab list).
        if incognito_loaded > 0 {
            rows.push(incognito_row(false));
        }
    }
    rows.sort_by(|a, b| {
        b.est_mb
            .total_cmp(&a.est_mb)
            .then_with(|| b.loaded.cmp(&a.loaded))
    });
    rows
}

pub fn build_budget(core: &Core) -> BudgetView {
    let settings = load_settings(&core.db);
    let now = now_ms();
    let active = core.active_id();
    let wl = &settings.whitelist;

    let mut live = 0usize;
    let mut preloaded = 0usize;
    let mut warm = 0usize;
    let mut cold = 0usize;
    let mut loaded = 0usize;
    let mut loaded_tabs = Vec::new();
    let mut cold_tabs = Vec::new();
    for (id, rt) in core.tabs.iter() {
        // 冷存只统计本会话内被冷存的标签：make_cold 会保留运行时条目
        // （label 置空），库里 state='cold' 还包含「本次会话从未打开」的
        // 标签，那些只是未打开，不算冷存。
        if rt.state == "cold" {
            cold += 1;
            // 面板里列出「谁被冷存了」，否则只有一个数字对不上号。
            let mask_incognito = rt.incognito && !core.in_incognito();
            let title = if mask_incognito {
                "无痕标签".to_string()
            } else if rt.title.is_empty() {
                domain_of(&rt.current_url)
            } else {
                rt.title.clone()
            };
            let url = if mask_incognito {
                String::new()
            } else {
                rt.current_url.clone()
            };
            cold_tabs.push(LoadedTabView {
                id: id.clone(),
                title,
                domain: domain_of(&url),
                state: "cold".into(),
                idle_secs: 0,
                root: false,
                root_reason: None,
                is_active: false,
                preloaded: false,
                incognito: rt.incognito,
            });
            continue;
        }
        if rt.label.is_none() {
            continue;
        }
        loaded += 1;
        // 「活跃」= 用户实际打开过的运行中标签（前台 + 后台），与侧栏
        // 运行中圆点同口径。悬停预加载的隐藏 webview 从未显示过
        // （revealed=false，且不是当前标签），单独计为「预载」，否则悬停
        // 扫过几个标签就会把活跃数顶上去。温存是 Windows 冻结态。
        let is_preloaded = !rt.revealed && active.as_deref() != Some(id.as_str());
        if is_preloaded {
            preloaded += 1;
        } else if rt.state == "warm" {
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
            preloaded: is_preloaded,
            incognito: rt.incognito,
        });
    }
    // active first, then most recently used
    loaded_tabs.sort_by(|a, b| b.is_active.cmp(&a.is_active));
    let group_mem = group_estimates(core, loaded);

    // 冷存已在上面按运行态条目统计（本会话被 GC 或手动冷存的标签）。
    // 不能按库里 state='cold' 计数：那会把「本次会话从未打开」的标签
    // 也算成冷存，与侧栏运行中圆点对不上。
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
        loaded,
        live,
        preloaded,
        warm,
        cold,
        archived,
        cap: settings.loaded_cap,
        warm_min: settings.warm_min,
        cold_min: settings.cold_min,
        warm_supported: WARM_FREEZE_SUPPORTED,
        restore_grace_min: (RESTORE_GRACE_MS / 60_000) as u32,
        cache_quota_mb: settings.cache_quota_mb,
        cache_mb: core.cache_mb,
        cache_supported: crate::cache::SUPPORTED,
        cache_cleared_at: core.cache_cleared_at,
        cache_checked_at: core.cache_checked_at,
        reclaim_lag: cfg!(target_os = "macos"),
        loaded_tabs,
        cold_tabs,
        group_mem,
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

/// 进程采样（以及随采样一起推送的预算事件）的节流间隔。GC 轮询本身仍是
/// 4 秒——状态判定、探测、保险库/缓存 tick 都需要这个粒度；只是「整机进程
/// 枚举 + 预算推送」这一块在没有任何变化时按这个间隔降频。
const GC_SAMPLE_IDLE_MS: i64 = 15_000;

fn last_sample() -> &'static Mutex<(i64, (usize, Option<String>))> {
    static S: OnceLock<Mutex<(i64, (usize, Option<String>))>> = OnceLock::new();
    S.get_or_init(|| Mutex::new((0, (0, None))))
}

/// 本轮是否需要重新采样进程内存/CPU。标签集合或活跃标签变化时立即采样
/// （新开/关闭/切换标签后面板必须马上跟上），其余情况最多 15 秒一次。
fn sample_due(shell: &Shell, now: i64) -> bool {
    let fp = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        (core.tabs.len(), core.active_id())
    };
    let mut last = last_sample().lock().unwrap();
    if last.0 != 0 && now - last.0 < GC_SAMPLE_IDLE_MS && last.1 == fp {
        return false;
    }
    *last = (now, fp);
    true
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

    // 1) refresh memory stats（节流：无变化时 15 秒一次，见 `sample_due`）
    let sample = sample_due(shell, now_ms());
    let mem = if sample {
        memory_stats()
    } else {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.mem.clone()
    };

    // 1.5) cache quota: measure the WebView data dir (throttled to once a
    // minute) and clear the HTTP cache once it passes `cache_quota_mb`.
    crate::cache::tick(shell);

    // 1.6) 密码保险库自动锁定：闲置超时 / 锁屏 / 休眠唤醒。
    crate::vault::tick(shell);
    crate::vault::autofill::prune_stale(shell);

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
                    // Evaluating script on a suspended WebView2 would resume it
                    // and undo the freeze; a frozen page cannot start playback
                    // anyway, so skip probing warm tabs there.
                    && !(WARM_FREEZE_SUPPORTED && rt.state == "warm")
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
                    rt.capture = v.get("capture").and_then(|x| x.as_bool()).unwrap_or(false);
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
    let mut to_freeze: Vec<String> = Vec::new();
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
            let (state_now, idle, eff, root) = {
                let rt = core.tabs.get(id).unwrap();
                let idle = now - rt.hidden_since.unwrap_or(now);
                let eff = effective_idle(&core, id, rt, now);
                let root = root_reason(&core, id, rt, active.as_deref(), &wl).is_some();
                (rt.state.clone(), idle, eff, root)
            };
            let mut warmed_now = false;
            // GC Roots never enter the warm tier: freezing a call or a tab that
            // is playing audio would stop it mid-flight.
            if WARM_FREEZE_SUPPORTED && state_now == "live" && idle >= warm_ms && !root {
                if let Some(rt) = core.tabs.get_mut(id) {
                    rt.state = "warm".into();
                }
                if !core.is_incognito_tab(id) {
                    let _ = core.db.execute(
                        "UPDATE nodes SET state = 'warm' WHERE id = ?1",
                        rusqlite::params![id],
                    );
                }
                if let Some(lbl) = core.tabs.get(id).and_then(|rt| rt.label.clone()) {
                    to_freeze.push(lbl);
                }
                warmed_now = true;
                changed = true;
            }
            // Without a freeze API the warm stage has no benefit, so live tabs
            // fall straight to cold at the cold threshold.
            let cold_ready = if WARM_FREEZE_SUPPORTED {
                state_now == "warm" || warmed_now
            } else {
                state_now == "live" || state_now == "warm" || warmed_now
            };
            if cold_ready && cold_due(eff, idle, cold_ms) && !root {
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
                    let rt = core.tabs.get(id).unwrap();
                    (effective_idle(&core, id, rt, now), id.clone())
                })
                .collect();
            // Largest effective idle first: recently restored, often revisited
            // and expensive-to-rebuild tabs are pushed to the back.
            candidates.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, id) in candidates {
                if remaining <= cap {
                    break;
                }
                to_cold.push(id);
                remaining -= 1;
            }
        }

        // memory budget: a hard trigger on the measured footprint, unlike the
        // cap which only bounds the loaded tab count. One tab per cooldown so
        // a lagging engine (macOS) is not reaped past what it has released.
        let over_budget = core.mem_budget_mb > 0.0 && core.mem.total_mb > core.mem_budget_mb;
        if memory_reap_due(over_budget, now, core.mem_reaped_at) {
            let candidate = over_budget_candidate(&core, now, active.as_deref(), &wl, &to_cold);
            if let Some(id) = candidate {
                to_cold.push(id);
                core.mem_reaped_at = now;
                changed = true;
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
    // Suspend freshly warmed tabs (Windows only; no-op elsewhere). A tab that
    // also went cold already lost its webview, so its label simply misses.
    for label in &to_freeze {
        shell.set_frozen(label, true);
    }

    // 4) push budget snapshot（采样节流为 15 秒，且与上次量化后一致时也跳过：
    //    进程内存与 CPU 每次采样都有小幅抖动，逐轮推送只会让外壳反复重绘）
    let budget = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        build_budget(&core)
    };
    if sample && budget_worth_emitting(&budget) {
        shell.emit("budget", budget);
    }
}

/// 上次推送的预算指纹；只在 GC 线程里读写。
fn last_budget_key() -> &'static Mutex<Option<String>> {
    static K: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    K.get_or_init(|| Mutex::new(None))
}

/// 预算快照的「是否值得推送」指纹。内存按整数 MB、CPU 按 0.5%、标签闲置时长
/// 按 5 秒桶、组估算按整数 MB 量化，使采样噪声不再触发推送；标签标题、状态、
/// Root 标记、上限与缓存字段变化仍会照常推送。
fn budget_key(b: &BudgetView) -> String {
    let mut q = b.clone();
    for v in [
        &mut q.total_mb,
        &mut q.self_mb,
        &mut q.engine_mb,
        &mut q.app_mb,
        &mut q.tab_mb,
        &mut q.memory_budget_mb,
        &mut q.cache_mb,
    ] {
        *v = v.round();
    }
    q.cpu_percent = (q.cpu_percent * 2.0).round() / 2.0;
    for t in &mut q.loaded_tabs {
        t.idle_secs /= 5;
    }
    for g in &mut q.group_mem {
        g.est_mb = g.est_mb.round();
    }
    serde_json::to_string(&q).unwrap_or_default()
}

/// 指纹与上次推送一致就不推送：进程内存与 CPU 每轮采样都有小幅抖动，
/// 逐轮推送只会让外壳反复重绘。
fn budget_worth_emitting(b: &BudgetView) -> bool {
    let key = budget_key(b);
    let mut last = last_budget_key().lock().unwrap();
    if last.as_deref() == Some(key.as_str()) {
        return false;
    }
    *last = Some(key);
    true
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
        // 有 webview 的标签默认按「已显示过」处理；预载用例单独把
        // revealed 置回 false。
        rt.revealed = label.is_some();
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
        core.mem.tab_mb = 400.0;

        let b = build_budget(&core);
        assert_eq!(b.loaded, 2);
        assert_eq!(b.live, 1);
        assert_eq!(b.warm, 1);
        assert_eq!(b.cold, 1);
        assert_eq!(b.archived, 1);
        assert_eq!(b.cap, 7);
        assert_eq!(b.warm_supported, cfg!(target_os = "windows"));
        assert_eq!(b.memory_budget_mb, 3072.0);
        assert_eq!(b.loaded_tabs.len(), 2);
        assert_eq!(b.loaded_tabs[0].id, "t1");
        assert!(b.loaded_tabs[0].is_active);
        assert_eq!(b.loaded_tabs[0].root_reason.as_deref(), Some("当前标签"));
        assert_eq!(b.loaded_tabs[1].id, "t2");
        assert_eq!(b.loaded_tabs[1].state, "warm");
        assert!(!b.loaded_tabs[1].is_active);
        assert!(b.loaded_tabs[1].root_reason.is_none());

        // Group estimate: tab renderer total split evenly over the two loaded
        // tabs, archived nodes never counted.
        assert_eq!(b.group_mem.len(), 1);
        let g = &b.group_mem[0];
        assert_eq!(g.id, inbox_group_id(&core.db, &ws).unwrap());
        assert_eq!(g.name, "默认分组");
        assert_eq!(g.kind, "inbox");
        assert_eq!(g.tabs, 3);
        assert_eq!(g.loaded, 2);
        assert!(!g.incognito);
        assert!((g.est_mb - 400.0).abs() < 0.01);
    }

    #[test]
    fn build_budget_background_tabs_are_live_and_db_cold_rows_not_counted() {
        let (mut core, ws) = seeded_core();
        let gid = inbox_group_id(&core.db, &ws).unwrap();
        core.db
            .execute(
                "INSERT INTO nodes (id, workspace_id, group_id, url, norm_url, title, state, created_at, accessed_at)
                 VALUES ('t5', ?1, ?2, 'https://bg.example/', 'https://bg.example/', 'bg', 'live', 1, 1)",
                params![ws, gid],
            )
            .unwrap();
        // Simulate stale persisted rows: a hover-preloaded tab (t2) still says
        // `cold` in the DB, and a DB `live` row (t3) has no webview right now.
        core.db
            .execute("UPDATE nodes SET state = 'cold' WHERE id = 't2'", [])
            .unwrap();
        core.db
            .execute("UPDATE nodes SET state = 'live' WHERE id = 't3'", [])
            .unwrap();
        let r1 = rt_for(&core, "t1", "live", Some("w1"));
        let r2 = rt_for(&core, "t2", "warm", Some("w2"));
        // Hidden background live tab (GC Root / pending cold): loaded, but not
        // the visible tab and not warm.
        let r5 = rt_for(&core, "t5", "live", Some("w5"));
        core.tabs.insert("t1".into(), r1);
        core.tabs.insert("t2".into(), r2);
        core.tabs.insert("t5".into(), r5);
        core.active.insert(ws.clone(), Some("t1".into()));

        let b = build_budget(&core);
        assert_eq!(b.loaded, 3);
        assert_eq!(b.live, 2, "visible + background tabs both count as active");
        assert_eq!(b.preloaded, 0);
        assert_eq!(b.warm, 1);
        assert_eq!(
            b.cold, 0,
            "DB cold rows never opened this session are not cold-stored"
        );
        assert_eq!(b.archived, 1);

        // A tab evicted this session keeps a runtime entry (label cleared);
        // that is what shows up as 冷存.
        let mut r4 = rt_for(&core, "t4", "cold", None);
        r4.label = None;
        core.tabs.insert("t4".into(), r4);
        // A hover-preloaded tab holds a webview but was never revealed: it is
        // 预载, not 活跃.
        core.db
            .execute(
                "INSERT INTO nodes (id, workspace_id, group_id, url, norm_url, title, state, created_at, accessed_at)
                 VALUES ('t6', ?1, ?2, 'https://pre.example/', 'https://pre.example/', 'pre', 'cold', 1, 1)",
                params![ws, gid],
            )
            .unwrap();
        let mut r6 = rt_for(&core, "t6", "live", Some("w6"));
        r6.revealed = false;
        r6.hidden_since = Some(now_ms());
        core.tabs.insert("t6".into(), r6);
        let b = build_budget(&core);
        assert_eq!(b.loaded, 4);
        assert_eq!(b.live, 2);
        assert_eq!(b.preloaded, 1);
        assert_eq!(b.cold, 1);
    }

    #[test]
    fn effective_idle_protects_restored_and_revisited_tabs() {
        let (core, _ws) = seeded_core();
        let now = 1_800_000_000_000;
        let mut rt = rt_for(&core, "t1", "warm", Some("w1"));
        rt.hidden_since = Some(now - 20 * 60_000);
        // A plain idle tab scores its raw idle time.
        assert_eq!(effective_idle(&core, "t1", &rt, now), 20 * 60_000);

        // Just restored: the remaining grace window is subtracted.
        rt.restored_at = now - 60_000;
        assert_eq!(effective_idle(&core, "t1", &rt, now), 11 * 60_000);

        // Often revisited, deep back-stack and a saved scroll position push the
        // tab past the cold threshold entirely.
        rt.restored_at = 0;
        core.db
            .execute(
                "UPDATE nodes SET visit_count = 100, accessed_at = ?1 WHERE id = 't1'",
                params![now],
            )
            .unwrap();
        rt.url_seq.push("https://example.com/b".into());
        rt.scroll_y = 800;
        let eff = effective_idle(&core, "t1", &rt, now);
        assert!(eff < 0, "expected protection to cancel idle, got {eff}");
    }

    #[test]
    fn budget_key_ignores_sampling_noise_but_tracks_real_changes() {
        let (mut core, ws) = seeded_core();
        let r1 = rt_for(&core, "t1", "live", Some("w1"));
        core.tabs.insert("t1".into(), r1);
        core.active.insert(ws, Some("t1".into()));
        core.mem_budget_mb = 3072.0;
        core.mem.total_mb = 512.0;
        let mut b = build_budget(&core);

        // 采样噪声（不到 1MB 的内存抖动、0.5% 以内的 CPU 抖动、同一个 5 秒桶
        // 内的闲置时长）不改变指纹，避免每轮都推送。
        let base = budget_key(&b);
        b.total_mb += 0.4;
        b.cpu_percent += 0.2;
        b.loaded_tabs[0].idle_secs += 2;
        assert_eq!(budget_key(&b), base);

        // 整数 MB、标签状态与上限变化必须改变指纹。
        b.total_mb += 1.0;
        assert_ne!(budget_key(&b), base);
        b.total_mb -= 1.0;
        assert_eq!(budget_key(&b), base);
        b.cap += 1;
        assert_ne!(budget_key(&b), base);
    }

    #[test]
    fn is_payment_flow_matches_known_hosts_and_paths() {
        assert!(is_payment_flow("https://www.paypal.com/signin"));
        assert!(is_payment_flow("https://checkout.stripe.com/c/pay/x"));
        assert!(is_payment_flow("https://shop.example.com/checkout/step-2"));
        assert!(is_payment_flow("https://shop.example.com/cart/checkout?x=1"));
        assert!(!is_payment_flow("https://notpaypal.com/"));
        assert!(!is_payment_flow("https://example.com/payment-methods-explained"));
        assert!(!is_payment_flow("about:blank"));
    }

    #[test]
    fn root_reason_flags_capture_and_payment_flow() {
        let (core, _ws) = seeded_core();
        let now = now_ms();
        let mut rt = rt_for(&core, "t1", "warm", Some("w1"));

        // Camera/microphone capture wins over media: a call tab must not be
        // reloaded even when nothing is audibly playing.
        rt.capture = true;
        assert_eq!(
            root_reason(&core, "t1", &rt, None, &[]).as_deref(),
            Some("会议/摄像头占用")
        );
        rt.capture = false;
        assert!(root_reason(&core, "t1", &rt, None, &[]).is_none());

        core.db
            .execute(
                "UPDATE nodes SET url = 'https://shop.example.com/checkout/step-2',
                 norm_url = 'https://shop.example.com/checkout/step-2', accessed_at = ?1
                 WHERE id = 't1'",
                params![now],
            )
            .unwrap();
        assert_eq!(
            root_reason(&core, "t1", &rt, None, &[]).as_deref(),
            Some("支付流程")
        );
        // An abandoned checkout ages out of the flow window.
        core.db
            .execute(
                "UPDATE nodes SET accessed_at = ?1 WHERE id = 't1'",
                params![now - 2 * 3600_000],
            )
            .unwrap();
        assert!(root_reason(&core, "t1", &rt, None, &[]).is_none());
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
        core.mem.tab_mb = 250.0;

        // Normal workspace: accounted by state only, no title/domain.
        let b = build_budget(&core);
        let row = b.loaded_tabs.iter().find(|t| t.id == "p_one").unwrap();
        assert!(row.incognito);
        assert_eq!(row.title, "无痕标签");
        assert_eq!(row.domain, "");
        let g = b.group_mem.iter().find(|g| g.incognito).unwrap();
        assert_eq!(g.name, "无痕标签");
        assert_eq!((g.loaded, g.tabs), (1, 1));
        assert!((g.est_mb - 250.0).abs() < 0.01);

        // Inside incognito the same row is fully visible.
        core.workspace = crate::browser::INCOGNITO_WS.to_string();
        let b = build_budget(&core);
        let row = b.loaded_tabs.iter().find(|t| t.id == "p_one").unwrap();
        assert_eq!(row.title, "Secret Title");
        assert_eq!(row.domain, "secret.example");
        if cfg!(target_os = "windows") {
            assert_eq!(row.root_reason.as_deref(), Some("无痕会话保活"));
        }
        // The synthetic incognito group is the only group inside the session.
        assert_eq!(b.group_mem.len(), 1);
        let g = &b.group_mem[0];
        assert!(g.incognito);
        assert_eq!(g.id, crate::browser::INCOGNITO_GROUP);
        assert_eq!(g.name, "无痕标签");
        assert_eq!((g.loaded, g.tabs), (1, 1));
        assert!((g.est_mb - 250.0).abs() < 0.01);
    }

    #[test]
    fn memory_reap_respects_budget_and_cooldown() {
        assert!(!memory_reap_due(false, MEM_REAP_COOLDOWN_MS, 0));
        assert!(memory_reap_due(true, MEM_REAP_COOLDOWN_MS, 0));
        assert!(!memory_reap_due(true, MEM_REAP_COOLDOWN_MS - 1, 0));
        assert!(!memory_reap_due(
            true,
            100_000,
            100_000 - MEM_REAP_COOLDOWN_MS + 1
        ));
    }

    #[test]
    fn over_budget_candidate_skips_active_roots_and_queued() {
        let (mut core, ws) = seeded_core();
        let mut active_rt = rt_for(&core, "t1", "live", Some("w1"));
        active_rt.hidden_since = Some(1_000);
        core.tabs.insert("t1".into(), active_rt);
        core.active.insert(ws, Some("t1".into()));

        let mut warm_rt = rt_for(&core, "t2", "warm", Some("w2"));
        warm_rt.hidden_since = Some(1_000);
        core.tabs.insert("t2".into(), warm_rt);

        // Pinned stays even though it is loaded, idle and not active.
        core.db
            .execute("UPDATE nodes SET pinned = 1 WHERE id = 't4'", [])
            .unwrap();
        let mut pinned_rt = rt_for(&core, "t4", "live", Some("w4"));
        pinned_rt.hidden_since = Some(1_000);
        core.tabs.insert("t4".into(), pinned_rt);

        let now = 1_000 + 30 * 60_000;
        assert_eq!(
            over_budget_candidate(&core, now, Some("t1"), &[], &[]).as_deref(),
            Some("t2")
        );
        // A tab already queued by the cap sweep must not be picked twice.
        assert!(
            over_budget_candidate(&core, now, Some("t1"), &[], &["t2".into()]).is_none()
        );
    }

    #[test]
    fn duplicate_site_tabs_lose_protection() {
        let (mut core, _ws) = seeded_core();
        let now = 1_800_000_000_000;
        let mut a = rt_for(&core, "t1", "live", Some("w1"));
        a.hidden_since = Some(now - 10 * 60_000);
        core.tabs.insert("t1".into(), a);
        assert_eq!(
            effective_idle(&core, "t1", core.tabs.get("t1").unwrap(), now),
            10 * 60_000
        );

        // t2's node URL is sub.example.com, a different host: no discount.
        let mut b = rt_for(&core, "t2", "live", Some("w2"));
        b.hidden_since = Some(now - 10 * 60_000);
        core.tabs.insert("t2".into(), b);
        assert_eq!(
            effective_idle(&core, "t1", core.tabs.get("t1").unwrap(), now),
            10 * 60_000
        );

        // Same host on the other loaded tab: five minutes less protection.
        core.tabs.get_mut("t2").unwrap().current_url = "https://example.com/b".into();
        assert_eq!(
            effective_idle(&core, "t1", core.tabs.get("t1").unwrap(), now),
            15 * 60_000
        );
    }

    #[test]
    fn parse_pss_reads_rollup_line() {
        let rollup = "Rss:              348248 kB\nPss:              270112 kB\nPss_Anon:         200000 kB\nShared_Clean:      60000 kB\n";
        assert_eq!(parse_pss_kb(rollup), Some(270112));
        assert_eq!(parse_pss_kb("Rss: 1 kB\n"), None);
        assert_eq!(parse_pss_kb(""), None);
    }

    #[test]
    fn private_memory_of_self_is_positive_and_bounded() {
        // On every supported platform the private/proportional measure of
        // this test process must exist and not exceed a generous RSS bound.
        // A bogus FFI offset or bit position would read garbage here.
        let rss_bound = 4u64 * 1024 * 1024 * 1024;
        let bytes = private_memory_bytes(std::process::id(), rss_bound);
        assert!(bytes > 0, "private memory read as zero");
        assert!(bytes <= rss_bound, "private memory {bytes} over bound");
    }

    #[cfg(windows)]
    #[test]
    fn windows_private_memory_does_not_silently_fall_back_to_rss() {
        // Passing a 1-byte sentinel as the RSS fallback makes a failed platform
        // call observable: the old QueryWorkingSetEx path (zeroed addresses)
        // always failed and returned the fallback verbatim.
        let pid = std::process::id();
        let bytes = private_memory_bytes(pid, 1);
        assert!(bytes > 256 * 1024, "private working set fell back to RSS sentinel: {bytes}");
        // Private working set is a subset of the total working set (RSS); allow
        // slack for sampling skew while other tests allocate/free memory.
        let mut sys = System::new();
        sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
        let rss = sys.process(Pid::from_u32(pid)).map(|p| p.memory()).unwrap_or(0);
        assert!(rss > 0, "sysinfo could not read own RSS");
        assert!(
            bytes <= rss + rss / 10 + 1024 * 1024,
            "private working set {bytes} exceeds RSS {rss} beyond slack"
        );
    }

    #[test]
    fn cap_candidate_skips_active_roots_and_activating() {
        let (mut core, ws) = seeded_core();
        let now = 1_800_000_000_000;

        let mut active_rt = rt_for(&core, "t1", "live", Some("w1"));
        active_rt.hidden_since = Some(now - 60 * 60_000);
        core.tabs.insert("t1".into(), active_rt);
        core.active.insert(ws, Some("t1".into()));

        // Longest idle, but pinned: a Root, never the candidate.
        core.db
            .execute("UPDATE nodes SET pinned = 1 WHERE id = 't4'", [])
            .unwrap();
        let mut pinned_rt = rt_for(&core, "t4", "live", Some("w4"));
        pinned_rt.hidden_since = Some(now - 60 * 60_000);
        core.tabs.insert("t4".into(), pinned_rt);

        // Plain idle tab: the only eligible candidate.
        let mut idle_rt = rt_for(&core, "t2", "warm", Some("w2"));
        idle_rt.hidden_since = Some(now - 20 * 60_000);
        core.tabs.insert("t2".into(), idle_rt);

        assert_eq!(
            cap_candidate(&core, now, "t3", &[]).as_deref(),
            Some("t2")
        );
        // The tab being activated is never reaped to make room for itself.
        assert!(cap_candidate(&core, now, "t2", &[]).is_none());
    }

    #[test]
    fn cap_candidate_reaps_oldest_before_recently_restored() {
        let (mut core, ws) = seeded_core();
        let now = 1_800_000_000_000;
        core.active.insert(ws, Some("t3".into()));

        let mut old_rt = rt_for(&core, "t1", "live", Some("w1"));
        old_rt.hidden_since = Some(now - 30 * 60_000);
        core.tabs.insert("t1".into(), old_rt);

        // Hidden just as long, but restored a minute ago: grace protects it
        // during a rapid restore sequence.
        let mut fresh_rt = rt_for(&core, "t2", "live", Some("w2"));
        fresh_rt.hidden_since = Some(now - 30 * 60_000);
        fresh_rt.restored_at = now - 60_000;
        core.tabs.insert("t2".into(), fresh_rt);

        assert_eq!(
            cap_candidate(&core, now, "t3", &[]).as_deref(),
            Some("t1")
        );
    }

    #[test]
    fn cold_due_timer_path_and_hard_deadline() {
        let cold = 15 * 60_000;
        // Timer path: effective idle past threshold.
        assert!(cold_due(cold, cold, cold));
        assert!(!cold_due(cold - 1, cold - 1, cold));
        // Grace/keep bonuses hold effective idle negative, but the hard
        // deadline still reaps at cold_min + slack.
        assert!(!cold_due(-600_000, cold + COLD_DEADLINE_SLACK_MS - 1, cold));
        assert!(cold_due(-600_000, cold + COLD_DEADLINE_SLACK_MS, cold));
    }
}
