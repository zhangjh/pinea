//! Site permission policy.
//!
//! Defaults: notifications are always denied; camera, microphone and
//! geolocation are asked per origin and remembered in `site_permissions`.
//!
//! The actual prompt lives in the shell UI. Page scripts reach it through
//! `pinea-bridge://` navigations (intercepted in `browser::on_navigation`),
//! which gives us an async request/response channel without exposing Tauri
//! IPC to remote origins. Native WebKit permission callbacks (camera/mic on
//! macOS, all kinds on Windows) happen *after* the page-level prompt, so they
//! only consult the grant recorded for the tab's current document.

use crate::browser::{self, AppState};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

pub const KINDS: [&str; 3] = ["camera", "microphone", "geolocation"];


#[derive(Clone, Debug)]
pub struct PendingPerm {
    pub tab_id: String,
    pub page_req_id: String,
    pub origin: String,
    pub kind: String,
    /// Incognito decisions live in the session only, never in the DB.
    pub incognito: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct PermissionRequestEvent {
    pub token: String,
    pub kind: String,
    pub origin: String,
    /// True when the choice is remembered for the incognito session only.
    pub incognito: bool,
}

pub fn normalize_origin(raw: &str) -> Option<String> {
    let u = url::Url::parse(raw).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    let origin = u.origin().ascii_serialization();
    if origin == "null" || origin.is_empty() {
        None
    } else {
        Some(origin)
    }
}

pub fn decision(conn: &rusqlite::Connection, origin: &str, kind: &str) -> Option<String> {
    conn.query_row(
        "SELECT decision FROM site_permissions WHERE origin = ?1 AND kind = ?2",
        params![origin, kind],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn set_decision(conn: &rusqlite::Connection, origin: &str, kind: &str, allow: bool) {
    let _ = conn.execute(
        "INSERT INTO site_permissions (origin, kind, decision, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(origin, kind) DO UPDATE SET decision = excluded.decision, updated_at = excluded.updated_at",
        params![
            origin,
            kind,
            if allow { "allow" } else { "deny" },
            crate::db::now_ms()
        ],
    );
}

fn eval_answer(app: &AppHandle, tab_id: &str, page_req_id: &str, allow: bool) {
    let js = format!(
        "window.__qzPermAnswer && window.__qzPermAnswer({}, {})",
        serde_json::to_string(page_req_id).unwrap_or_else(|_| "\"\"".into()),
        if allow { "true" } else { "false" }
    );
    browser::eval_in_tab(app, tab_id, &js);
}

/// Origin of the tab's current main-frame document. The page-facing origin in
/// bridge messages is untrusted; compare against this before reading or
/// writing decisions so a page cannot ask on behalf of another origin.
fn actual_origin(app: &AppHandle, tab_id: &str) -> Option<String> {
    let label = {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        core.tabs.get(tab_id).and_then(|rt| rt.label.clone())
    }?;
    let window = app.get_window("main")?;
    let wv = window.get_webview(&label)?;
    let url = wv.url().ok()?;
    normalize_origin(url.as_str())
}

/// Record a grant for the tab's live webview so the native permission handler
/// answers `Allow` only when the shell UI actually approved this document.
pub fn set_grant(app: &AppHandle, tab_id: &str, kind: &str, allow: bool) {
    let st = app.state::<AppState>();
    let mut core = st.0.lock().unwrap();
    let Some(label) = core.tabs.get(tab_id).and_then(|rt| rt.label.clone()) else {
        return;
    };
    if allow {
        core.perm_grants
            .entry(label)
            .or_default()
            .insert(kind.to_string());
    } else if let Some(set) = core.perm_grants.get_mut(&label) {
        set.remove(kind);
    }
}

/// Native permission callback (wry): camera/mic/geolocation on macOS or
/// WebView2 on Windows. Only allow when the page already asked the shell and
/// the user approved for this document.
pub fn has_grant(app: &AppHandle, label: &str, kind: &str) -> bool {
    let st = app.state::<AppState>();
    let core = st.0.lock().unwrap();
    core.perm_grants
        .get(label)
        .map(|set| set.contains(kind))
        .unwrap_or(false)
}

#[derive(Deserialize)]
struct PermReq {
    #[serde(default)]
    id: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    origin: String,
}

/// `pinea-bridge://perm?d={"id","kind","origin"}` from the injected shim.
pub fn handle_bridge(app: &AppHandle, tab_id: &str, u: &url::Url) {
    let Some(raw) = u
        .query_pairs()
        .find(|(k, _)| k == "d")
        .map(|(_, v)| v.to_string())
    else {
        return;
    };
    let Ok(req) = serde_json::from_str::<PermReq>(&raw) else {
        return;
    };
    if req.id.is_empty() || req.id.len() > 80 {
        return;
    }
    let valid_kind = KINDS.contains(&req.kind.as_str());
    let claimed = normalize_origin(&req.origin);
    let actual = actual_origin(app, tab_id);
    if !valid_kind || claimed.is_none() || actual.is_none() || claimed != actual {
        eval_answer(app, tab_id, &req.id, false);
        return;
    }
    let origin = actual.unwrap();
    let (existing, incognito) = {
        let st = app.state::<AppState>();
        let core = st.0.lock().unwrap();
        if core.is_incognito_tab(tab_id) {
            let d = core.incognito.as_ref().and_then(|session| {
                session
                    .perm_decisions
                    .get(&(origin.clone(), req.kind.clone()))
                    .map(|allow| if *allow { "allow".to_string() } else { "deny".to_string() })
            });
            (d, true)
        } else {
            (decision(&core.db, &origin, &req.kind), false)
        }
    };
    match existing.as_deref() {
        Some("allow") => {
            set_grant(app, tab_id, &req.kind, true);
            eval_answer(app, tab_id, &req.id, true);
        }
        Some("deny") => {
            set_grant(app, tab_id, &req.kind, false);
            eval_answer(app, tab_id, &req.id, false);
        }
        _ => {
            let token = crate::db::new_id("pm");
            {
                let st = app.state::<AppState>();
                let mut core = st.0.lock().unwrap();
                core.pending_perms.insert(
                    token.clone(),
                    PendingPerm {
                        tab_id: tab_id.to_string(),
                        page_req_id: req.id,
                        origin: origin.clone(),
                        kind: req.kind.clone(),
                        incognito,
                    },
                );
            }
            let _ = app.emit(
                "permission-request",
                PermissionRequestEvent {
                    token,
                    kind: req.kind,
                    origin,
                    incognito,
                },
            );
        }
    }
}

/// Shell UI answered a permission prompt; remember the choice and resume the page.
#[tauri::command]
pub async fn answer_permission(app: AppHandle, token: String, allow: bool) -> Result<(), String> {
    let pending = {
        let st = app.state::<AppState>();
        let mut core = st.0.lock().unwrap();
        let Some(p) = core.pending_perms.remove(&token) else {
            return Ok(());
        };
        if p.incognito {
            if let Some(session) = core.incognito.as_mut() {
                session
                    .perm_decisions
                    .insert((p.origin.clone(), p.kind.clone()), allow);
            }
        } else {
            set_decision(&core.db, &p.origin, &p.kind, allow);
        }
        p
    };
    set_grant(&app, &pending.tab_id, &pending.kind, allow);
    eval_answer(&app, &pending.tab_id, &pending.page_req_id, allow);
    Ok(())
}

#[derive(Deserialize)]
struct GeoReq {
    #[serde(default)]
    id: String,
    #[serde(default)]
    origin: String,
}

fn eval_geo(app: &AppHandle, tab_id: &str, req_id: &str, payload: serde_json::Value) {
    let js = format!(
        "window.__qzGeoResult && window.__qzGeoResult({}, {})",
        serde_json::to_string(req_id).unwrap_or_else(|_| "\"\"".into()),
        payload
    );
    browser::eval_in_tab(app, tab_id, &js);
}

/// `pinea-bridge://geo?d={"id","origin"}`: position fix via CoreLocation.
pub fn handle_geo_bridge(app: &AppHandle, tab_id: &str, u: &url::Url) {
    let Some(raw) = u
        .query_pairs()
        .find(|(k, _)| k == "d")
        .map(|(_, v)| v.to_string())
    else {
        return;
    };
    let Ok(req) = serde_json::from_str::<GeoReq>(&raw) else {
        return;
    };
    if req.id.is_empty() || req.id.len() > 80 {
        return;
    }
    let claimed = normalize_origin(&req.origin);
    let actual = actual_origin(app, tab_id);
    let allowed = claimed.is_some()
        && claimed == actual
        && actual.is_some_and(|origin| {
            let st = app.state::<AppState>();
            let core = st.0.lock().unwrap();
            if core.is_incognito_tab(tab_id) {
                core.incognito
                    .as_ref()
                    .and_then(|session| {
                        session
                            .perm_decisions
                            .get(&(origin.clone(), "geolocation".to_string()))
                            .copied()
                    })
                    .unwrap_or(false)
            } else if core.was_closed_incognito_tab(tab_id) {
                false
            } else {
                decision(&core.db, &origin, "geolocation").as_deref() == Some("allow")
            }
        });
    if !allowed {
        eval_geo(
            app,
            tab_id,
            &req.id,
            serde_json::json!({ "ok": false, "code": 1, "message": "User denied Geolocation" }),
        );
        return;
    }
    #[cfg(target_os = "macos")]
    geo::locate(app, tab_id, &req.id);
    #[cfg(not(target_os = "macos"))]
    eval_geo(
        app,
        tab_id,
        &req.id,
        serde_json::json!({ "ok": false, "code": 2, "message": "Position unavailable" }),
    );
}

/// macOS geolocation provider. WKWebView has no geolocation permission API on
/// macOS (WebKit always rejects `navigator.geolocation`), so after the shell
/// prompt approves the origin we resolve the position through CoreLocation.
#[cfg(target_os = "macos")]
mod geo {
    use super::*;
    use objc2::encode::{Encode, Encoding};
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, NSObject, Sel};
    use objc2::ClassType;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    #[link(name = "CoreLocation", kind = "framework")]
    extern "C" {}

    #[repr(C)]
    #[derive(Copy, Clone, Debug, Default)]
    struct Coord {
        latitude: f64,
        longitude: f64,
    }
    // SAFETY: matches `CLLocationCoordinate2D` (two C doubles).
    unsafe impl Encode for Coord {
        const ENCODING: Encoding =
            Encoding::Struct("CLLocationCoordinate2D", &[Encoding::Double, Encoding::Double]);
    }

    struct MainPtrs(*mut AnyObject, *mut AnyObject);
    // SAFETY: only ever touched inside `run_on_main_thread` closures.
    unsafe impl Send for MainPtrs {}

    static MANAGER: Mutex<Option<MainPtrs>> = Mutex::new(None);
    static POS: Mutex<Option<(f64, f64, f64)>> = Mutex::new(None);
    static ERR: Mutex<Option<(i64, String)>> = Mutex::new(None);

    unsafe extern "C" fn did_update_locations(
        _this: &mut AnyObject,
        _cmd: Sel,
        _manager: &AnyObject,
        locations: &AnyObject,
    ) {
        let last: *mut AnyObject = unsafe { msg_send![locations, lastObject] };
        if last.is_null() {
            return;
        }
        let coord: Coord = unsafe { msg_send![last, coordinate] };
        let acc: f64 = unsafe { msg_send![last, horizontalAccuracy] };
        if coord.latitude.is_finite() && coord.longitude.is_finite() {
            let acc = if acc.is_finite() && acc > 0.0 { acc } else { 0.0 };
            if let Ok(mut g) = POS.lock() {
                *g = Some((coord.latitude, coord.longitude, acc));
            }
        }
    }

    unsafe extern "C" fn did_fail(
        _this: &mut AnyObject,
        _cmd: Sel,
        _manager: &AnyObject,
        error: &AnyObject,
    ) {
        let code: i64 = unsafe { msg_send![error, code] };
        // CLErrorDenied = 1, everything else is transient/unavailable.
        let entry = if code == 1 {
            (1, "系统未授权定位".to_string())
        } else {
            (2, "无法获取当前位置".to_string())
        };
        if let Ok(mut e) = ERR.lock() {
            *e = Some(entry);
        }
    }

    fn delegate_instance() -> *mut AnyObject {
        static CLS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
        let cls = *CLS.get_or_init(|| -> Option<&'static AnyClass> {
            let mut b = ClassBuilder::new(c"PineaLocationDelegate", NSObject::class())?;
            unsafe {
                b.add_method(
                    objc2::sel!(locationManager:didUpdateLocations:),
                    did_update_locations
                        as unsafe extern "C" fn(
                            &'static mut AnyObject,
                            Sel,
                            &'static AnyObject,
                            &'static AnyObject,
                        ),
                );
                b.add_method(
                    objc2::sel!(locationManager:didFailWithError:),
                    did_fail
                        as unsafe extern "C" fn(
                            &'static mut AnyObject,
                            Sel,
                            &'static AnyObject,
                            &'static AnyObject,
                        ),
                );
            }
            Some(b.register())
        });
        let Some(cls) = cls else {
            return std::ptr::null_mut();
        };
        let obj: *mut AnyObject = unsafe { msg_send![cls, new] };
        obj
    }

    fn manager() -> Option<(*mut AnyObject, *mut AnyObject)> {
        let mut lock = MANAGER.lock().unwrap();
        if let Some(p) = lock.as_ref() {
            return Some((p.0, p.1));
        }
        let cls = AnyClass::get(c"CLLocationManager")?;
        let mgr: *mut AnyObject = unsafe { msg_send![cls, new] };
        if mgr.is_null() {
            return None;
        }
        let delegate = delegate_instance();
        if !delegate.is_null() {
            let _: () = unsafe { msg_send![mgr, setDelegate: delegate] };
        }
        *lock = Some(MainPtrs(mgr, delegate));
        Some((mgr, delegate))
    }

    enum Poll {
        Pending,
        Pos { lat: f64, lon: f64, acc: f64 },
        Err(i64, String),
    }

    fn start() -> Option<(i64, String)> {
        if let Ok(mut p) = POS.lock() {
            *p = None;
        }
        if let Ok(mut e) = ERR.lock() {
            *e = None;
        }
        let (mgr, _) = manager()?;
        let status: i64 = unsafe { msg_send![mgr, authorizationStatus] };
        match status {
            0 => {
                // Not determined yet: macOS shows its location prompt for Pinea.
                let _: () = unsafe { msg_send![mgr, requestWhenInUseAuthorization] };
                None
            }
            1 | 2 => Some((1, "系统未授权定位".into())),
            3 | 4 => {
                let _: () = unsafe { msg_send![mgr, startUpdatingLocation] };
                None
            }
            _ => Some((2, "定位服务不可用".into())),
        }
    }

    fn poll() -> Poll {
        if let Ok(e) = ERR.lock() {
            if let Some((code, msg)) = e.as_ref() {
                return Poll::Err(*code, msg.clone());
            }
        }
        if let Ok(g) = POS.lock() {
            if let Some((lat, lon, acc)) = *g {
                return Poll::Pos { lat, lon, acc };
            }
        }
        let Some((mgr, _)) = manager() else {
            return Poll::Err(2, "定位服务不可用".into());
        };
        let status: i64 = unsafe { msg_send![mgr, authorizationStatus] };
        match status {
            0 => Poll::Pending,
            1 | 2 => Poll::Err(1, "系统未授权定位".into()),
            3 | 4 => {
                let _: () = unsafe { msg_send![mgr, startUpdatingLocation] };
                Poll::Pending
            }
            _ => Poll::Err(2, "定位服务不可用".into()),
        }
    }

    fn stop() {
        if let Some((mgr, _)) = manager() {
            let _: () = unsafe { msg_send![mgr, stopUpdatingLocation] };
        }
    }

    pub fn locate(app: &AppHandle, tab_id: &str, req_id: &str) {
        let app = app.clone();
        let tab_id = tab_id.to_string();
        let req_id = req_id.to_string();
        std::thread::spawn(move || {
            let (tx, rx) = std::sync::mpsc::channel();
            let a = app.clone();
            let _ = a.run_on_main_thread(move || {
                let _ = tx.send(start());
            });
            let started = rx.recv_timeout(Duration::from_secs(3)).ok().flatten();
            if let Some((code, msg)) = started {
                eval_geo(
                    &app,
                    &tab_id,
                    &req_id,
                    serde_json::json!({ "ok": false, "code": code, "message": msg }),
                );
                return;
            }
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if Instant::now() > deadline {
                    let _ = app.run_on_main_thread(stop);
                    eval_geo(
                        &app,
                        &tab_id,
                        &req_id,
                        serde_json::json!({ "ok": false, "code": 3, "message": "定位超时" }),
                    );
                    return;
                }
                std::thread::sleep(Duration::from_millis(150));
                let (tx2, rx2) = std::sync::mpsc::channel();
                let a2 = app.clone();
                let _ = a2.run_on_main_thread(move || {
                    let _ = tx2.send(poll());
                });
                match rx2.recv_timeout(Duration::from_secs(2)) {
                    Ok(Poll::Pending) => continue,
                    Ok(Poll::Pos { lat, lon, acc }) => {
                        let _ = app.run_on_main_thread(stop);
                        eval_geo(
                            &app,
                            &tab_id,
                            &req_id,
                            serde_json::json!({ "ok": true, "lat": lat, "lon": lon, "acc": acc, "ts": crate::db::now_ms() }),
                        );
                        return;
                    }
                    Ok(Poll::Err(code, msg)) => {
                        let _ = app.run_on_main_thread(stop);
                        eval_geo(
                            &app,
                            &tab_id,
                            &req_id,
                            serde_json::json!({ "ok": false, "code": code, "message": msg }),
                        );
                        return;
                    }
                    Err(_) => continue,
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> rusqlite::Connection {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE site_permissions (
                origin TEXT NOT NULL,
                kind TEXT NOT NULL,
                decision TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (origin, kind)
            );",
        )
        .unwrap();
        c
    }

    #[test]
    fn normalize_origin_reduces_to_scheme_host_port() {
        assert_eq!(
            normalize_origin("https://Example.COM/path?q=1#f").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            normalize_origin("http://localhost:3000/x").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            normalize_origin("https://example.com:443/").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            normalize_origin("http://example.com:80/").as_deref(),
            Some("http://example.com")
        );
        for bad in [
            "file:///tmp/a.html",
            "data:text/html,hi",
            "about:blank",
            "not a url",
            "",
        ] {
            assert_eq!(normalize_origin(bad), None, "{bad}");
        }
    }

    #[test]
    fn decisions_default_to_none_and_persist_per_origin_kind() {
        let c = conn();
        assert_eq!(decision(&c, "https://a.example", "camera"), None);

        set_decision(&c, "https://a.example", "camera", true);
        assert_eq!(decision(&c, "https://a.example", "camera").as_deref(), Some("allow"));
        assert_eq!(decision(&c, "https://a.example", "microphone"), None);
        assert_eq!(decision(&c, "https://b.example", "camera"), None);

        set_decision(&c, "https://a.example", "camera", false);
        assert_eq!(decision(&c, "https://a.example", "camera").as_deref(), Some("deny"));

        set_decision(&c, "https://a.example", "microphone", true);
        assert_eq!(decision(&c, "https://a.example", "camera").as_deref(), Some("deny"));
        assert_eq!(decision(&c, "https://a.example", "microphone").as_deref(), Some("allow"));
    }
}
