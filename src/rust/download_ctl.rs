//! Pause / resume / cancel for in-flight downloads.
//!
//! wry only reports download start and completion, so the engine-side download
//! objects are tracked here:
//!
//! - macOS: `WKDownload` (WebKit's download handle). wry hands the download its
//!   delegate right when WebKit creates it; a process-wide swizzle on
//!   `-[WKDownload setDelegate:]` captures that object so Pinea can call
//!   `cancel:` (pause keeps the resume data WebKit hands back, stop discards it
//!   and deletes the partial file) and `resumeDownloadFromResumeData:` /
//!   `startDownloadUsingRequest:` to continue. The original download keeps
//!   wry's delegate so destination decisions and completion events flow through
//!   the existing `prepare_download` / `finish_download` path; resumed
//!   downloads get `DlDelegate` because their `originalRequest` is nil.
//!
//! Pause keeps WebKit's resume data after zeroing the Range start it embeds
//! (see `patch_resume_data`); otherwise a second pause→resume skips bytes.
//!
//! Everything in the macOS registry is main-thread only (WebKit objects are
//! `MainThreadOnly`); commands arriving on the IPC worker hop to the main
//! thread first.

use crate::shell::Shell;

#[cfg(target_os = "macos")]
mod mac {
    use super::Shell;
    use crate::browser::emit_state;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, NSObject, ProtocolObject, Sel};
    use objc2::{define_class, msg_send, sel, ClassType, DeclaredClass, MainThreadMarker, MainThreadOnly};
    use objc2_foundation::{
        NSError, NSObjectProtocol, NSString, NSURL, NSURLRequest, NSURLResponse, NSData,
    };
    use objc2_web_kit::{WKDownload, WKDownloadDelegate, WKWebView};
    use rusqlite::params;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::Once;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Phase {
        /// Engine download running.
        Active,
        /// Pause requested: `cancel:` in flight, waiting for resume data.
        Pausing,
        /// Stopped with resume data kept; no engine download alive.
        Paused,
        /// Resume requested: waiting for WebKit to hand back a new WKDownload.
        Resuming,
        /// Stop requested: `cancel:` in flight, waiting to delete the file.
        Canceling,
    }

    struct Handle {
        id: i64,
        tab_id: String,
        url: String,
        filename: String,
        path: PathBuf,
        download: Option<Retained<WKDownload>>,
        delegate: Option<Retained<ProtocolObject<dyn WKDownloadDelegate>>>,
        webview: Option<Retained<WKWebView>>,
        request: Option<Retained<NSURLRequest>>,
        resume_data: Option<Retained<NSData>>,
        phase: Phase,
        /// The engine's didFail for the pause cancel has been seen.
        pause_fail_seen: bool,
        /// User pressed stop while the pause cancel was still in flight.
        stop_when_paused: bool,
    }

    /// A WKDownload whose delegate wry just set, not yet matched to a record.
    /// `bound_id` is set when the download is a resume Pinea initiated.
    struct Pending {
        ptr: usize,
        download: Retained<WKDownload>,
        url: Option<String>,
        bound_id: Option<i64>,
    }

    #[derive(Default)]
    struct Registry {
        pending: Vec<Pending>,
        handles: HashMap<i64, Handle>,
    }

    thread_local! {
        static REG: RefCell<Registry> = RefCell::new(Registry::default());
    }

    static INSTALLED: Once = Once::new();
    static ORIG_SET_DELEGATE: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

    /// Swizzle `-[WKDownload setDelegate:]` once. Must run on the main thread
    /// after WebKit is loaded and before the first download starts.
    pub(crate) fn install() {
        INSTALLED.call_once(|| unsafe {
            let Some(cls) = AnyClass::get(c"WKDownload") else {
                eprintln!("pinea: download control: WKDownload class not found");
                return;
            };
            let Some(method) = cls.instance_method(sel!(setDelegate:)) else {
                eprintln!("pinea: download control: -[WKDownload setDelegate:] not found");
                return;
            };
            let hook: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) =
                hooked_set_delegate;
            let prev = method.set_implementation(std::mem::transmute::<
                unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject),
                Imp,
            >(hook));
            ORIG_SET_DELEGATE.store(prev as *mut (), Ordering::Release);
        });
    }

    unsafe extern "C-unwind" fn hooked_set_delegate(
        this: *mut AnyObject,
        sel: Sel,
        delegate: *mut AnyObject,
    ) {
        let orig = ORIG_SET_DELEGATE.load(Ordering::Acquire);
        if !orig.is_null() {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) =
                unsafe { std::mem::transmute(orig) };
            unsafe { f(this, sel, delegate) };
        }
        if MainThreadMarker::new().is_some() {
            record_delegate(this, delegate);
        }
    }

    fn download_url(dl: &WKDownload) -> Option<String> {
        unsafe {
            let req = dl.originalRequest()?;
            let url = req.URL()?;
            Some(url.absoluteString()?.to_string())
        }
    }

    fn record_delegate(this: *mut AnyObject, delegate: *mut AnyObject) {
        if this.is_null() {
            return;
        }
        // Pinea's own delegate (resumed / restarted downloads) is tracked by
        // record, not by the wry-delegate capture path.
        if !delegate.is_null() {
            let cls = unsafe { (*delegate).class() };
            if std::ptr::eq(cls, DlDelegate::class()) {
                return;
            }
        }
        let Some(dl) = (unsafe { Retained::retain(this.cast::<WKDownload>()) }) else {
            return;
        };
        let ptr = Retained::as_ptr(&dl) as usize;
        let url = download_url(&dl);
        REG.with(|r| {
            let mut reg = r.borrow_mut();
            if let Some(p) = reg.pending.iter_mut().find(|p| p.ptr == ptr) {
                p.download = dl;
                if url.is_some() {
                    p.url = url;
                }
                return;
            }
            if delegate.is_null() {
                return;
            }
            reg.pending.push(Pending {
                ptr,
                download: dl,
                url,
                bound_id: None,
            });
        });
    }

    fn is_main_thread() -> bool {
        MainThreadMarker::new().is_some()
    }

    /// Forget a captured WKDownload whose download was denied / canceled
    /// before Pinea created a record for it (save dialog canceled, directory
    /// unusable, ...).
    pub(crate) fn drop_pending(url: &str) {
        if !is_main_thread() {
            return;
        }
        REG.with(|r| {
            let mut reg = r.borrow_mut();
            if let Some(idx) = reg
                .pending
                .iter()
                .rposition(|p| p.bound_id.is_none() && p.url.as_deref() == Some(url))
                .or_else(|| {
                    reg.pending
                        .iter()
                        .rposition(|p| p.bound_id.is_none() && p.url.is_none())
                })
            {
                reg.pending.remove(idx);
            }
        });
    }

    pub(crate) fn bind_new(id: i64, tab_id: &str, url: &str, filename: &str, path: &Path) {
        if !is_main_thread() {
            return;
        }
        REG.with(|r| {
            let mut reg = r.borrow_mut();
            let idx = reg
                .pending
                .iter()
                .position(|p| p.bound_id.is_none() && p.url.as_deref() == Some(url))
                .or_else(|| {
                    reg.pending
                        .iter()
                        .rposition(|p| p.bound_id.is_none() && p.url.is_none())
                });
            let Some(idx) = idx else {
                eprintln!("pinea: download control: no WKDownload captured for {url}");
                return;
            };
            let p = reg.pending.remove(idx);
            let dl = p.download;
            let webview = unsafe { dl.webView() };
            let request = unsafe { dl.originalRequest() };
            let delegate = unsafe { dl.delegate() };
            reg.handles.insert(
                id,
                Handle {
                    id,
                    tab_id: tab_id.to_string(),
                    url: url.to_string(),
                    filename: filename.to_string(),
                    path: path.to_path_buf(),
                    download: Some(dl),
                    delegate,
                    webview,
                    request,
                    resume_data: None,
                    phase: Phase::Active,
                    pause_fail_seen: false,
                    stop_when_paused: false,
                },
            );
        });
    }

    /// Delegate for downloads Pinea starts itself (resume / restart): wry's
    /// delegate assumes `originalRequest` is non-nil, which is not true for
    /// WKDownload objects handed back by `resumeDownloadFromResumeData:`.
    struct DlDelegateIvars {
        shell: Shell,
        tab_id: String,
        url: String,
        path: PathBuf,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = DlDelegateIvars]
        struct DlDelegate;

        unsafe impl NSObjectProtocol for DlDelegate {}

        unsafe impl WKDownloadDelegate for DlDelegate {
            #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
            fn decide_destination(
                &self,
                _download: &WKDownload,
                _response: &NSURLResponse,
                _suggested_filename: &NSString,
                completion_handler: &block2::DynBlock<dyn Fn(*mut NSURL)>,
            ) {
                let iv = self.ivars();
                let ns_path = NSString::from_str(&iv.path.to_string_lossy());
                let url = NSURL::fileURLWithPath_isDirectory(&ns_path, false);
                let ptr = Retained::as_ptr(&url) as *mut NSURL;
                completion_handler.call((ptr,));
            }

            #[unsafe(method(downloadDidFinish:))]
            fn download_did_finish(&self, _download: &WKDownload) {
                let iv = self.ivars();
                crate::browser::finish_download(&iv.shell, &iv.tab_id, &iv.url, true);
            }

            #[unsafe(method(download:didFailWithError:resumeData:))]
            fn download_did_fail(
                &self,
                _download: &WKDownload,
                _error: &NSError,
                _resume_data: Option<&NSData>,
            ) {
                let iv = self.ivars();
                crate::browser::finish_download(&iv.shell, &iv.tab_id, &iv.url, false);
            }
        }
    );

    impl DlDelegate {
        fn new(
            mtm: MainThreadMarker,
            shell: &Shell,
            tab_id: &str,
            url: &str,
            path: &Path,
        ) -> Retained<Self> {
            let delegate = mtm.alloc::<DlDelegate>().set_ivars(DlDelegateIvars {
                shell: shell.clone(),
                tab_id: tab_id.to_string(),
                url: url.to_string(),
                path: path.to_path_buf(),
            });
            unsafe { msg_send![super(delegate), init] }
        }
    }

    fn set_record_state(shell: &Shell, id: i64, state: &str) {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if id < 0 {
            if let Some(session) = core.incognito.as_mut() {
                if let Some(d) = session.downloads.iter_mut().find(|d| d.id == id) {
                    d.state = state.to_string();
                }
            }
        } else {
            let _ = core.db.execute(
                "UPDATE downloads SET state = ?1 WHERE id = ?2",
                params![state, id],
            );
        }
    }

    fn set_tab_downloading(shell: &Shell, tab_id: &str, on: bool) {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if let Some(rt) = core.tabs.get_mut(tab_id) {
            rt.downloading = on;
        }
    }

    fn record_state_for_url(shell: &Shell, tab_id: &str, url: &str) -> Option<String> {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let incognito = core.is_incognito_tab(tab_id) || core.was_closed_incognito_tab(tab_id);
        if incognito {
            core.incognito.as_ref().and_then(|s| {
                s.downloads
                    .iter()
                    .rev()
                    .find(|d| d.url == url)
                    .map(|d| d.state.clone())
            })
        } else {
            core.db
                .query_row(
                    "SELECT state FROM downloads WHERE url = ?1 ORDER BY created_at DESC LIMIT 1",
                    params![url],
                    |r| r.get::<_, String>(0),
                )
                .ok()
        }
    }

    /// True when a `download_completed` callback is just the engine reaction
    /// to our own pause/stop, not a real completion/failure to report.
    pub(crate) fn suppress_finish(shell: &Shell, tab_id: &str, url: &str) -> bool {
        if !is_main_thread() {
            return false;
        }
        let from_handle = REG.with(|r| {
            let mut reg = r.borrow_mut();
            let Some(h) = reg
                .handles
                .values_mut()
                .filter(|h| h.tab_id == tab_id && h.url == url)
                .max_by_key(|h| h.id)
            else {
                return false;
            };
            match h.phase {
                Phase::Pausing | Phase::Paused | Phase::Canceling => {
                    h.pause_fail_seen = true;
                    true
                }
                Phase::Resuming | Phase::Active => false,
            }
        });
        if from_handle {
            return true;
        }
        matches!(
            record_state_for_url(shell, tab_id, url).as_deref(),
            Some("pausing") | Some("paused") | Some("canceled")
        )
    }

    /// Drop the engine handle once a download reached a terminal state
    /// through the normal finish path.
    pub(crate) fn release(tab_id: &str, url: &str) {
        if !is_main_thread() {
            return;
        }
        REG.with(|r| {
            let mut reg = r.borrow_mut();
            let id = reg
                .handles
                .values()
                .filter(|h| h.tab_id == tab_id && h.url == url)
                .max_by_key(|h| h.id)
                .map(|h| h.id);
            if let Some(id) = id {
                reg.handles.remove(&id);
            }
        });
    }

    fn delete_partial(path: &Path) {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => eprintln!("pinea: download control: remove {} failed: {e}", path.display()),
        }
    }

    fn clear_tab_flag_if_idle(shell: &Shell, tab_id: &str) {
        let busy = REG.with(|r| {
            let reg = r.borrow();
            reg.handles
                .values()
                .any(|h| h.tab_id == tab_id && h.phase != Phase::Canceling)
        });
        if !busy {
            set_tab_downloading(shell, tab_id, false);
        }
    }

    fn on_stop_finished(shell: &Shell, id: i64) {
        let tab = REG.with(|r| r.borrow_mut().handles.remove(&id).map(|h| {
            delete_partial(&h.path);
            h.tab_id
        }));
        set_record_state(shell, id, "canceled");
        if let Some(tab) = tab {
            clear_tab_flag_if_idle(shell, &tab);
        }
        emit_state(shell);
    }

    fn data_bytes(d: &NSData) -> &[u8] {
        let ptr: *const u8 = unsafe { msg_send![d, bytes] };
        unsafe { std::slice::from_raw_parts(ptr, d.length()) }
    }

    /// After a *resumed* download is paused again WebKit hands back resume data
    /// whose `currentRequest` still carries the Range header of that resume.
    /// On the next resume the engine adds the local file size on top of that
    /// Range start, so the requested offset runs ahead and bytes get skipped.
    /// Zeroing the Range start makes it ask for `file size` again, which is
    /// exactly where the partial file ends. Replacements are digit-for-digit
    /// so the surrounding binary plists keep their layout.
    fn patch_plain(out: &mut [u8]) -> bool {
        let mut changed = false;
        for needle in [&b"bytes="[..], &b"bytes "[..]] {
            let mut i = 0;
            while i + needle.len() < out.len() {
                if &out[i..i + needle.len()] == needle {
                    let start = i + needle.len();
                    let mut j = start;
                    while j < out.len() && out[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j > start && j < out.len() && out[j] == b'-' {
                        for b in &mut out[start..j] {
                            *b = b'0';
                        }
                        changed = true;
                    }
                    i = j;
                } else {
                    i += 1;
                }
            }
        }
        changed
    }

    fn b64_decode(s: &[u8]) -> Option<Vec<u8>> {
        let val = |c: u8| -> Option<u32> {
            match c {
                b'A'..=b'Z' => Some((c - b'A') as u32),
                b'a'..=b'z' => Some((c - b'a' + 26) as u32),
                b'0'..=b'9' => Some((c - b'0' + 52) as u32),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        };
        let mut out = Vec::with_capacity(s.len() * 3 / 4);
        let mut buf = 0u32;
        let mut bits = 0u32;
        for &c in s {
            if c == b'=' {
                break;
            }
            let v = val(c)?;
            buf = (buf << 6) | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((buf >> bits) as u8);
            }
        }
        Some(out)
    }

    fn b64_encode(bytes: &[u8]) -> Vec<u8> {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::with_capacity((bytes.len() + 2) / 3 * 4);
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0];
            let b1 = *chunk.get(1).unwrap_or(&0);
            let b2 = *chunk.get(2).unwrap_or(&0);
            out.push(A[(b0 >> 2) as usize]);
            out.push(A[(((b0 & 3) << 4) | (b1 >> 4)) as usize]);
            out.push(if chunk.len() > 1 { A[(((b1 & 15) << 2) | (b2 >> 6)) as usize] } else { b'=' });
            out.push(if chunk.len() > 2 { A[(b2 & 63) as usize] } else { b'=' });
        }
        out
    }

    /// Resume data nests the request/response header lists as base64
    /// `bplist00` blobs (`__hhaa__`). Patch those as well, keeping every byte
    /// count intact so the outer archives stay valid.
    fn patch_resume_data(bytes: &[u8]) -> Option<Vec<u8>> {
        const NEEDLE: &[u8] = b"YnBsaXN0MDD";
        let mut out = bytes.to_vec();
        let mut changed = false;
        let mut i = 0;
        while i + NEEDLE.len() < out.len() {
            if &out[i..i + NEEDLE.len()] == NEEDLE {
                let mut j = i;
                while j < out.len()
                    && (out[j].is_ascii_alphanumeric() || out[j] == b'+' || out[j] == b'/' || out[j] == b'=')
                {
                    j += 1;
                }
                if let Some(mut blob) = b64_decode(&out[i..j]) {
                    if patch_plain(&mut blob) {
                        let enc = b64_encode(&blob);
                        if enc.len() == j - i {
                            out[i..j].copy_from_slice(&enc);
                            changed = true;
                        }
                    }
                }
                i = j;
            } else {
                i += 1;
            }
        }
        if patch_plain(&mut out) {
            changed = true;
        }
        changed.then_some(out)
    }

    fn on_pause_finished(shell: &Shell, id: i64, data: *mut NSData) {
        let outcome = REG.with(|r| {
            let mut reg = r.borrow_mut();
            let h = reg.handles.get_mut(&id)?;
            if !data.is_null() {
                if let Some(d) = unsafe { Retained::retain(data) } {
                    if d.length() > 0 {
                        let stored = match patch_resume_data(data_bytes(&d)) {
                            Some(patched) => unsafe {
                                NSData::dataWithBytes_length(patched.as_ptr().cast(), patched.len())
                            },
                            None => d,
                        };
                        h.resume_data = Some(stored);
                    }
                }
            }
            h.download = None;
            if h.stop_when_paused {
                h.phase = Phase::Canceling;
                Some((true, h.tab_id.clone()))
            } else {
                h.phase = Phase::Paused;
                Some((false, h.tab_id.clone()))
            }
        });
        match outcome {
            Some((true, _tab)) => on_stop_finished(shell, id),
            Some((false, _tab)) => {
                set_record_state(shell, id, "paused");
                emit_state(shell);
            }
            None => {}
        }
    }

    fn pause_main(shell: &Shell, id: i64) -> Result<(), String> {
        let dl = REG.with(|r| {
            let mut reg = r.borrow_mut();
            let h = reg.handles.get_mut(&id)?;
            if h.phase != Phase::Active {
                return None;
            }
            let dl = h.download.clone()?;
            h.phase = Phase::Pausing;
            Some(dl)
        });
        let Some(dl) = dl else {
            return Err("无法暂停该下载".into());
        };
        set_record_state(shell, id, "pausing");
        emit_state(shell);
        let sh = shell.clone();
        let block = RcBlock::new(move |data: *mut NSData| {
            on_pause_finished(&sh, id, data);
        });
        unsafe { dl.cancel(Some(&block)) };
        Ok(())
    }

    fn resume_main(shell: &Shell, id: i64) -> Result<(), String> {
        let info = REG.with(|r| {
            let mut reg = r.borrow_mut();
            let h = reg.handles.get_mut(&id)?;
            if h.phase != Phase::Paused {
                return None;
            }
            h.phase = Phase::Resuming;
            Some((
                h.resume_data.clone(),
                h.webview.clone(),
                h.request.clone(),
                h.path.clone(),
                h.tab_id.clone(),
            ))
        });
        let Some((resume_data, webview, request, path, tab_id)) = info else {
            return Err("无法继续该下载".into());
        };
        set_record_state(shell, id, "downloading");
        set_tab_downloading(shell, &tab_id, true);
        emit_state(shell);
        let sh = shell.clone();
        let completed = RcBlock::new(move |new_dl: NonNull<WKDownload>| {
            let dl = unsafe { Retained::retain(new_dl.as_ptr()) };
            let Some(dl) = dl else { return; };
            attach_resumed(&sh, id, dl);
        });
        let started = match (resume_data, webview) {
            (Some(data), Some(wv)) => {
                unsafe { wv.resumeDownloadFromResumeData_completionHandler(&data, &completed) };
                true
            }
            (None, Some(wv)) => {
                let Some(req) = request else { return Err("无法继续该下载".into()) };
                // 服务端不支持断点续传（WebKit 没有给 resume data）：从头重下。
                let _ = std::fs::remove_file(&path);
                unsafe { wv.startDownloadUsingRequest_completionHandler(&req, &completed) };
                true
            }
            _ => false,
        };
        if !started {
            set_record_state(shell, id, "failed");
            clear_tab_flag_if_idle(shell, &tab_id);
            emit_state(shell);
            return Err("无法继续该下载".into());
        }
        Ok(())
    }

    fn attach_resumed(shell: &Shell, id: i64, dl: Retained<WKDownload>) {
        let Some(mtm) = MainThreadMarker::new() else { return; };
        let meta = REG.with(|r| {
            r.borrow()
                .handles
                .get(&id)
                .map(|h| (h.tab_id.clone(), h.url.clone(), h.path.clone(), h.filename.clone()))
        });
        let Some((tab_id, url, path, filename)) = meta else {
            // The record was stopped while the resume handshake was in flight.
            let block = RcBlock::new(|_data: *mut NSData| {});
            unsafe { dl.cancel(Some(&block)) };
            return;
        };
        let delegate = DlDelegate::new(mtm, shell, &tab_id, &url, &path);
        let proto: Retained<ProtocolObject<dyn WKDownloadDelegate>> =
            ProtocolObject::from_retained(delegate);
        REG.with(|r| {
            let mut reg = r.borrow_mut();
            if let Some(h) = reg.handles.get_mut(&id) {
                h.download = Some(dl.clone());
                h.delegate = Some(proto.clone());
                h.phase = Phase::Active;
            }
        });
        unsafe { dl.setDelegate(Some(&proto)) };
        crate::browser::spawn_download_progress(shell, id, &filename, path);
        emit_state(shell);
    }

    fn stop_main(shell: &Shell, id: i64) -> Result<(), String> {
        enum Action {
            CancelLive(Retained<WKDownload>, String),
            Defer,
            Finish(String),
            Missing,
        }
        let action = REG.with(|r| {
            let mut reg = r.borrow_mut();
            let Some(h) = reg.handles.get_mut(&id) else {
                return Action::Missing;
            };
            match h.phase {
                Phase::Active | Phase::Resuming => match h.download.clone() {
                    Some(dl) => {
                        h.phase = Phase::Canceling;
                        Action::CancelLive(dl, h.tab_id.clone())
                    }
                    None => Action::Finish(h.tab_id.clone()),
                },
                Phase::Pausing => {
                    h.stop_when_paused = true;
                    Action::Defer
                }
                Phase::Paused => Action::Finish(h.tab_id.clone()),
                Phase::Canceling => Action::Missing,
            }
        });
        match action {
            Action::Defer => Ok(()),
            Action::Missing => Err("该下载已经结束".into()),
            Action::Finish(_tab) => {
                on_stop_finished(shell, id);
                Ok(())
            }
            Action::CancelLive(dl, _tab) => {
                set_record_state(shell, id, "canceled");
                emit_state(shell);
                let sh = shell.clone();
                let block = RcBlock::new(move |_data: *mut NSData| {
                    on_stop_finished(&sh, id);
                });
                unsafe { dl.cancel(Some(&block)) };
                Ok(())
            }
        }
    }

    pub(crate) fn pause(shell: &Shell, id: i64) -> Result<(), String> {
        let sh = shell.clone();
        on_main(sh, move |sh| pause_main(sh, id))
    }

    pub(crate) fn resume(shell: &Shell, id: i64) -> Result<(), String> {
        let sh = shell.clone();
        on_main(sh, move |sh| resume_main(sh, id))
    }

    pub(crate) fn cancel(shell: &Shell, id: i64) -> Result<(), String> {
        let sh = shell.clone();
        on_main(sh, move |sh| stop_main(sh, id))
    }

    fn on_main<F>(shell: Shell, f: F) -> Result<(), String>
    where
        F: FnOnce(&Shell) -> Result<(), String> + Send + 'static,
    {
        if shell.is_main_thread() {
            return f(&shell);
        }
        let sh = shell.clone();
        shell
            .run_on_main_blocking(move |_ms| f(&sh))
            .unwrap_or_else(|| Err("主线程不可用".into()))
    }
}

#[cfg(target_os = "macos")]
pub(crate) use mac::{
    bind_new, cancel, drop_pending, install, pause, release, resume, suppress_finish,
};

#[cfg(not(target_os = "macos"))]
pub(crate) fn install() {}

#[cfg(not(target_os = "macos"))]
pub(crate) fn bind_new(_id: i64, _tab_id: &str, _url: &str, _filename: &str, _path: &std::path::Path) {}

#[cfg(not(target_os = "macos"))]
pub(crate) fn drop_pending(_url: &str) {}

#[cfg(not(target_os = "macos"))]
pub(crate) fn suppress_finish(_shell: &Shell, _tab_id: &str, _url: &str) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn release(_tab_id: &str, _url: &str) {}

#[cfg(not(target_os = "macos"))]
pub(crate) fn pause(_shell: &Shell, _id: i64) -> Result<(), String> {
    Err("当前平台暂不支持暂停下载".into())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn resume(_shell: &Shell, _id: i64) -> Result<(), String> {
    Err("当前平台暂不支持继续下载".into())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn cancel(_shell: &Shell, _id: i64) -> Result<(), String> {
    Err("当前平台暂不支持停止下载".into())
}
