//! Debug-only scripted driver for local UI verification.
//! Enabled by setting PINEA_E2E to a script file path; not compiled in release.
#![cfg(debug_assertions)]

use crate::browser;
use crate::shell::Shell;
use std::time::Duration;

pub fn maybe_spawn(shell: Shell) {
    let Ok(path) = std::env::var("PINEA_E2E") else {
        return;
    };
    let Ok(script) = std::fs::read_to_string(path) else {
        println!("E2E script unreadable");
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        for line in script.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (cmd, rest) = match line.split_once(' ') {
                Some((c, r)) => (c, r),
                None => (line, ""),
            };
            match cmd {
                "wait" => {
                    let ms: u64 = rest.trim().parse().unwrap_or(500);
                    std::thread::sleep(Duration::from_millis(ms));
                }
                "js" => {
                    shell.eval("main", rest);
                }
                "evalq" => {
                    let _ = shell.eval_with_callback("main", rest, |v| {
                        println!("E2E_EVAL {}", v.chars().take(400).collect::<String>());
                    });
                    std::thread::sleep(Duration::from_millis(250));
                }
                "open" => {
                    if let Err(e) =
                        browser::open_url_internal(&shell, rest.trim(), Default::default())
                    {
                        println!("E2E open error: {e}");
                    }
                }
                "newtab" => {
                    let _ = browser::new_tab_internal(&shell);
                }
                "snapshot" => {
                    let snap = browser::snapshot_now(&shell);
                    println!(
                        "E2E_SNAPSHOT {}",
                        serde_json::to_string(&snap).unwrap_or_default()
                    );
                }
                "summary" => {
                    let snap = browser::snapshot_now(&shell);
                    println!(
                        "E2E_SUMMARY active={:?} loaded={} live={} warm={} cold={} archived={} total_mb={:.0} cap={}",
                        snap.active_tab,
                        snap.budget.loaded,
                        snap.budget.live,
                        snap.budget.warm,
                        snap.budget.cold,
                        snap.budget.archived,
                        snap.budget.total_mb,
                        snap.budget.cap
                    );
                    for g in &snap.groups {
                        for n in &g.nodes {
                            println!(
                                "E2E_NODE group={} state={} pinned={} retained={} title={:?} url={}",
                                g.name, n.state, n.pinned, n.retained, n.title, n.url
                            );
                        }
                    }
                    for n in &snap.pinned {
                        println!("E2E_PINNED state={} title={:?} url={}", n.state, n.title, n.url);
                    }
                }
                "pageeval" => {
                    let active = browser::snapshot_now(&shell).active_tab;
                    if let Some(id) = active {
                        browser::eval_in_tab(&shell, &id, rest);
                    }
                }
                "tabeval" => {
                    let active = browser::snapshot_now(&shell).active_tab;
                    if let Some(id) = active {
                        if let Some(label) = browser::tab_label_of(&shell, &id) {
                            let _ = shell.eval_with_callback(&label, rest, |v| {
                                println!(
                                    "E2E_TABEVAL {}",
                                    v.chars().take(900).collect::<String>()
                                );
                            });
                            std::thread::sleep(Duration::from_millis(450));
                        }
                    }
                }
                "menu" => {
                    crate::handle_menu(&shell, rest.trim());
                }
                "pagekey" => {
                    // Replay the real page-side shortcut path: open
                    // pinea-bridge://key in the active tab with its own token,
                    // so the action goes through the new-window handler ->
                    // handle_key_bridge -> handle_menu exactly like KEYS_JS.
                    let active = browser::snapshot_now(&shell).active_tab;
                    if let Some(id) = active {
                        let (label, token) = {
                            let st = shell.state();
                            let core = st.0.lock().unwrap();
                            let rt = core.tabs.get(&id);
                            (
                                rt.and_then(|r| r.label.clone()),
                                rt.and_then(|r| r.key_token.clone()),
                            )
                        };
                        if let (Some(label), Some(token)) = (label, token) {
                            let js = format!(
                                "window.open('pinea-bridge://key?d='+encodeURIComponent(JSON.stringify({{id:'{}',t:'{}'}})), '_blank')",
                                rest.trim(),
                                token
                            );
                            shell.eval(&label, &js);
                        }
                    }
                }
                "ctxdump" => {
                    let st = shell.state();
                    let core = st.0.lock().unwrap();
                    println!("E2E_CTX {:?}", core.pending_ctx);
                }
                "fullscreen" => {
                    crate::shell::window::toggle_fullscreen(&shell);
                }
                "cold" => {
                    browser::make_cold(&shell, rest.trim());
                }
                other => println!("E2E unknown command: {other}"),
            }
        }
        println!("E2E_DONE");
    });
}
