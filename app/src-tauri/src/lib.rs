use serde::Serialize;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use sysinfo::{Pid, ProcessesToUpdate, System};
use tauri::webview::WebviewBuilder;
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, Window, WindowEvent};

const SIDEBAR_W: f64 = 280.0;
const TOPBAR_H: f64 = 48.0;

#[derive(Clone, Copy, PartialEq)]
enum HideMode {
    Hide,
    Offscreen,
    Tiny,
}

struct ProtoState {
    hide_mode: HideMode,
    visible: Option<String>,
}

fn state() -> &'static Mutex<ProtoState> {
    static S: OnceLock<Mutex<ProtoState>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(ProtoState {
            hide_mode: HideMode::Hide,
            visible: None,
        })
    })
}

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

fn baseline() -> &'static Mutex<HashSet<Pid>> {
    static B: OnceLock<Mutex<HashSet<Pid>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Snapshot engine pids before any webview exists. Later only processes outside
/// this set are attributed to us — otherwise every WebKit app the user opens
/// during the test would be counted. PID reuse is possible in long sessions;
/// restart the prototype to re-capture.
fn capture_baseline() {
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

fn content_bounds(window: &Window) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let size = window.inner_size().unwrap_or_default();
    let w = size.width as f64 / scale;
    let h = size.height as f64 / scale;
    (
        // macOS child-webview Y is flipped (AppKit bottom-left origin
        // leaks through wry): y=0 leaves the gap at the top there.
        LogicalPosition::new(SIDEBAR_W, if cfg!(target_os = "macos") { 0.0 } else { TOPBAR_H }),
        LogicalSize::new((w - SIDEBAR_W).max(100.0), (h - TOPBAR_H).max(100.0)),
    )
}

fn apply_hide(wv: &tauri::Webview, mode: HideMode, bounds: (LogicalPosition<f64>, LogicalSize<f64>)) {
    match mode {
        HideMode::Hide => {
            let _ = wv.hide();
        }
        HideMode::Offscreen => {
            let _ = wv.show();
            let _ = wv.set_position(LogicalPosition::new(-10000.0, 0.0));
            let _ = wv.set_size(bounds.1);
        }
        HideMode::Tiny => {
            let _ = wv.show();
            let _ = wv.set_position(bounds.0);
            let _ = wv.set_size(LogicalSize::new(1.0, 1.0));
        }
    }
}

/// V1: create a child webview tab inside the main window.
/// Timing marks are injected so V3 can measure click-to-interactive.
/// Note: `Webview::close()` removes the manager entry synchronously, but the
/// native teardown is async, so the UI uses a fresh label per restore
/// (logical tab id != native label) instead of reusing this one.
#[tauri::command]
async fn open_tab(window: Window, label: String, url: String) -> Result<(), String> {
    if let Some(stale) = window.get_webview(&label) {
        let _ = stale.close();
    }
    let parsed: url::Url = url.parse().map_err(|e| format!("bad url: {e}"))?;
    let (pos, size) = content_bounds(&window);
    let builder = WebviewBuilder::new(&label, WebviewUrl::External(parsed)).initialization_script(
        "window.__qz={};\
         addEventListener('DOMContentLoaded',()=>{window.__qz.dcl=performance.now();\
           requestAnimationFrame(()=>{window.__qz.raf=performance.now();});});\
         addEventListener('load',()=>{window.__qz.load=performance.now();});",
    );
    window
        .add_child(builder, pos, size)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Show one tab; hide the rest using the selected hide mode (P0-2 experiment).
#[tauri::command]
async fn show_tab(window: Window, label: String) -> Result<(), String> {
    let bounds = content_bounds(&window);
    let mode = {
        let mut st = state().lock().unwrap();
        st.visible = Some(label.clone());
        st.hide_mode
    };
    for wv in window.webviews() {
        if wv.label() == "main" {
            continue;
        }
        if wv.label() == label {
            let _ = wv.set_position(bounds.0);
            let _ = wv.set_size(bounds.1);
            wv.show().map_err(|e| e.to_string())?;
        } else {
            apply_hide(&wv, mode, bounds);
        }
    }
    Ok(())
}

#[tauri::command]
fn set_hide_mode(mode: String) -> Result<(), String> {
    let m = match mode.as_str() {
        "hide" => HideMode::Hide,
        "offscreen" => HideMode::Offscreen,
        "tiny" => HideMode::Tiny,
        _ => return Err(format!("unknown hide mode {mode}")),
    };
    state().lock().unwrap().hide_mode = m;
    Ok(())
}

/// V2: destroy the webview (Cold state). Only the descriptor stays in UI.
#[tauri::command]
async fn cold_tab(window: Window, label: String) -> Result<(), String> {
    let wv = window
        .get_webview(&label)
        .ok_or_else(|| format!("tab {label} not found"))?;
    wv.close().map_err(|e| e.to_string())
}

/// V3: read injected timing marks {dcl, raf, load} in ms since navigation start.
#[tauri::command]
async fn page_timing(window: Window, label: String) -> Result<String, String> {
    let wv = window
        .get_webview(&label)
        .ok_or_else(|| format!("tab {label} not found"))?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    wv.eval_with_callback("JSON.stringify(window.__qz||null)", move |v| {
        let _ = tx.send(v);
    })
    .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        rx.recv_timeout(std::time::Duration::from_millis(500))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
struct MemoryReport {
    self_mb: f64,
    children_mb: f64,
    total_mb: f64,
    child_count: usize,
    cpu_percent: f64,
    method: String,
}

/// RSS of this process plus engine processes it owns.
/// Windows/Linux: parent-chain BFS (WebView2 / WebKitGTK children).
/// macOS: WebContent/Networking are XPC services parented to launchd
/// (ppid 1), so BFS misses them; they are picked up by baseline pid diff
/// (engine name + not present at startup). RSS double-counts shared pages;
/// use for trend. phys_footprint (mac) / Private Working Set (win) are the
/// preferred absolute metrics (TODO).
#[tauri::command]
fn memory_report() -> MemoryReport {
    static SYS: OnceLock<Mutex<System>> = OnceLock::new();
    let sys_mutex = SYS.get_or_init(|| Mutex::new(System::new()));
    let mut sys = sys_mutex.lock().unwrap();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let me = Pid::from_u32(std::process::id());
    let mut picked: HashSet<Pid> = HashSet::new();
    // 1) parent-chain BFS.
    let mut frontier = vec![me];
    while let Some(pid) = frontier.pop() {
        if !picked.insert(pid) {
            continue;
        }
        for (cpid, p) in sys.processes() {
            // sysinfo lists threads as processes on Linux; each thread
            // reports the full process RSS, so counting them multiplies
            // memory by thread count. Skip threads everywhere.
            if p.thread_kind().is_none() && p.parent() == Some(pid) {
                frontier.push(*cpid);
            }
        }
    }
    // 2) baseline diff for XPC / detached engine processes.
    let base = baseline().lock().unwrap();
    for (pid, p) in sys.processes() {
        if picked.contains(pid) || base.contains(pid) {
            continue;
        }
        if p.thread_kind().is_none() && is_engine_name(&p.name().to_string_lossy()) {
            picked.insert(*pid);
        }
    }
    let mut total: u64 = 0;
    let mut self_bytes: u64 = 0;
    let mut cpu = 0.0f32;
    for pid in &picked {
        if let Some(p) = sys.process(*pid) {
            total += p.memory();
            cpu += p.cpu_usage();
            if *pid == me {
                self_bytes = p.memory();
            }
        }
    }
    let mb = |b: u64| b as f64 / 1024.0 / 1024.0;
    MemoryReport {
        self_mb: mb(self_bytes),
        children_mb: mb(total.saturating_sub(self_bytes)),
        total_mb: mb(total),
        child_count: picked.len().saturating_sub(1),
        cpu_percent: cpu as f64,
        method: "parent-BFS + baseline pid diff; RSS trend only".into(),
    }
}

#[tauri::command]
fn list_tabs(app: AppHandle) -> Vec<String> {
    app.webviews()
        .keys()
        .filter(|l| *l != "main")
        .cloned()
        .collect()
}

/// Headless self-test (QIZHI_SELFTEST=1): V1 lifecycle + V2 cold reclaim +
/// V3 timing on data: pages, prints SELFTEST lines and exits.
/// For CI / sandbox runs under Xvfb; not a substitute for Win/Mac runs.
fn selftest(window: Window) {
    // Heavy = memory footprint PLUS ongoing timer/rAF work. A static page
    // idles at ~0 CPU in every hide mode, so the hide-mode comparison
    // (P0-2) would measure nothing; periodic work is what engine
    // visibility throttling is supposed to suppress.
    let heavy = "data:text/html,<title>heavy</title><script>\
        let a=[];for(let i=0;i<200000;i++)a.push({x:i,s:'x'.repeat(64)});\
        document.body.innerHTML='<h1>heavy</h1>'.repeat(2000);\
        let n=0;setInterval(()=>{let s=0;for(let i=0;i<600000;i++)s+=Math.sqrt(i+n);n=s;},50);\
        (function raf(){let s=0;for(let i=0;i<150000;i++)s+=Math.sqrt(i);n+=s;requestAnimationFrame(raf);})();</script>";
    let report = |tag: &str| {
        let r = memory_report();
        println!(
            "SELFTEST {tag} total_mb={:.1} children_mb={:.1} child_count={} cpu={:.1}",
            r.total_mb, r.children_mb, r.child_count, r.cpu_percent
        );
    };
    std::thread::sleep(std::time::Duration::from_secs(2));
    report("baseline");
    let mut failures = 0;
    for round in 0..5 {
        for i in 0..10 {
            let label = format!("st{round}-{i}");
            if let Err(e) = tauri::async_runtime::block_on(open_tab(
                window.clone(),
                label.clone(),
                heavy.to_string(),
            )) {
                println!("SELFTEST open_fail {label} {e}");
                failures += 1;
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
        if round == 0 {
            report("10_tabs_open");
            // Hide-mode comparison (P0-2): show one, hide rest in each
            // mode. Settle 6s (throttling ramps are not instant), then
            // average CPU over 3 samples 2s apart; a single 1s sample
            // is noise, as the first Linux run showed.
            for mode in ["hide", "offscreen", "tiny"] {
                let _ = set_hide_mode(mode.to_string());
                let _ = tauri::async_runtime::block_on(show_tab(window.clone(), "st0-0".into()));
                std::thread::sleep(std::time::Duration::from_secs(6));
                // Discard the first reading: sysinfo CPU% spans the
                // whole settle window (including the mode switch), so
                // it would contaminate the average. Prime, then take
                // 3 samples over clean 2s intervals.
                let _ = memory_report();
                let mut cpu_sum = 0.0;
                for _ in 0..3 {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    cpu_sum += memory_report().cpu_percent;
                }
                println!(
                    "SELFTEST hide_mode_{mode} cpu_avg={:.1} samples=3",
                    cpu_sum / 3.0
                );
                report(&format!("hide_mode_{mode}"));
            }
        }
        for i in 0..10 {
            let label = format!("st{round}-{i}");
            if let Err(e) = tauri::async_runtime::block_on(cold_tab(window.clone(), label)) {
                println!("SELFTEST cold_fail {e}");
                failures += 1;
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
        report(&format!("round{round}_all_cold"));
    }
    // V3: restore one tab and poll timing marks
    let t0 = std::time::Instant::now();
    let _ = tauri::async_runtime::block_on(open_tab(
        window.clone(),
        "st-restore".into(),
        "data:text/html,<title>r</title>hello".into(),
    ));
    let mut timing = String::new();
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if let Ok(raw) =
            tauri::async_runtime::block_on(page_timing(window.clone(), "st-restore".into()))
        {
            if raw.contains("load") {
                timing = raw;
                break;
            }
        }
    }
    println!(
        "SELFTEST restore wall_ms={} timing={}",
        t0.elapsed().as_millis(),
        timing
    );
    println!("SELFTEST done failures={failures}");
    std::process::exit(if failures == 0 { 0 } else { 1 });
}

pub fn run() {
    capture_baseline();
    tauri::Builder::default()
        .setup(|app| {
            // P1-6: child webviews are native layers; follow window resize.
            if let Some(window) = app.get_window("main") {
                let win = window.clone();
                window.on_window_event(move |event| {
                    if let WindowEvent::Resized(_) = event {
                        let bounds = content_bounds(&win);
                        let (visible, mode) = {
                            let st = state().lock().unwrap();
                            (st.visible.clone(), st.hide_mode)
                        };
                        for wv in win.webviews() {
                            if wv.label() == "main" {
                                continue;
                            }
                            if Some(wv.label().to_string()) == visible {
                                let _ = wv.set_position(bounds.0);
                                let _ = wv.set_size(bounds.1);
                            } else {
                                apply_hide(&wv, mode, bounds);
                            }
                        }
                    }
                });
            }
            if std::env::var("QIZHI_SELFTEST").is_ok() {
                if let Some(window) = app.get_window("main") {
                    std::thread::spawn(move || selftest(window));
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_tab,
            show_tab,
            set_hide_mode,
            cold_tab,
            page_timing,
            memory_report,
            list_tabs
        ])
        .run(tauri::generate_context!())
        .expect("error while running qizhi prototype");
}
