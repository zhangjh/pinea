use serde::Serialize;
use sysinfo::{Pid, ProcessesToUpdate, System};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, Window};
use tauri::webview::WebviewBuilder;

const SIDEBAR_W: f64 = 300.0;

fn content_bounds(window: &Window) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let size = window.inner_size().unwrap_or_default();
    let w = size.width as f64 / scale;
    let h = size.height as f64 / scale;
    (
        LogicalPosition::new(SIDEBAR_W, 0.0),
        LogicalSize::new((w - SIDEBAR_W).max(100.0), h.max(100.0)),
    )
}

/// V1: create a child webview tab inside the main window.
#[tauri::command]
async fn open_tab(window: Window, label: String, url: String) -> Result<(), String> {
    if window.get_webview(&label).is_some() {
        return Err(format!("tab {label} already exists"));
    }
    let parsed: url::Url = url.parse().map_err(|e| format!("bad url: {e}"))?;
    let (pos, size) = content_bounds(&window);
    let builder = WebviewBuilder::new(&label, WebviewUrl::External(parsed));
    window
        .add_child(builder, pos, size)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Show one tab, hide the rest (pre-step of Warm state).
#[tauri::command]
async fn show_tab(window: Window, label: String) -> Result<(), String> {
    let (pos, size) = content_bounds(&window);
    for wv in window.webviews() {
        if wv.label() == "main" {
            continue;
        }
        if wv.label() == label {
            let _ = wv.set_position(pos);
            let _ = wv.set_size(size);
            wv.show().map_err(|e| e.to_string())?;
        } else {
            let _ = wv.hide();
        }
    }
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

#[derive(Serialize)]
struct MemoryReport {
    self_mb: f64,
    children_mb: f64,
    total_mb: f64,
    child_count: usize,
}

/// RSS of this process plus all descendants (webview renderer processes).
/// Shared pages are double-counted; use for trend, not absolute value.
#[tauri::command]
fn memory_report() -> MemoryReport {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let me = Pid::from_u32(std::process::id());
    let mut total: u64 = 0;
    let mut self_bytes: u64 = 0;
    let mut child_count = 0usize;
    // BFS over parent links.
    let mut frontier = vec![me];
    let mut seen = std::collections::HashSet::new();
    while let Some(pid) = frontier.pop() {
        if !seen.insert(pid) {
            continue;
        }
        if let Some(p) = sys.process(pid) {
            total += p.memory();
            if pid == me {
                self_bytes = p.memory();
            } else {
                child_count += 1;
            }
        }
        for (cpid, p) in sys.processes() {
            if p.parent() == Some(pid) {
                frontier.push(*cpid);
            }
        }
    }
    let mb = |b: u64| b as f64 / 1024.0 / 1024.0;
    MemoryReport {
        self_mb: mb(self_bytes),
        children_mb: mb(total.saturating_sub(self_bytes)),
        total_mb: mb(total),
        child_count,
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

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            open_tab,
            show_tab,
            cold_tab,
            memory_report,
            list_tabs
        ])
        .run(tauri::generate_context!())
        .expect("error while running qizhi prototype");
}
