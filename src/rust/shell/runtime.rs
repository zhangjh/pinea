//! Threading helpers for the tao + wry shell.
//!
//! Rules:
//! - tao windows and wry webviews are created, mutated and dropped only on the
//!   main (event loop) thread; everything else goes through `Shell::run_on_main`.
//! - Blocking work (SQLite, filesystem, waits) runs on worker threads: IPC
//!   commands use the static tokio blocking pool, webview events (page load,
//!   navigation bridges, titles, new windows, download completion) share one
//!   dedicated serial thread so their ordering is preserved.

use std::sync::{mpsc, Mutex, OnceLock};

fn rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("tokio runtime")
    })
}

/// Run a blocking closure on the shared tokio blocking pool.
pub fn spawn_blocking<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    let _ = rt().spawn_blocking(f);
}

/// Ordered task queue for wry webview callbacks. A single worker thread keeps
/// Started -> Finished -> title ordering identical to the old event thread.
pub fn spawn_event<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    type Job = Box<dyn FnOnce() + Send + 'static>;
    static TX: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        let _ = std::thread::Builder::new()
            .name("pinea-events".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job();
                }
            });
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap().send(Box::new(f));
}
