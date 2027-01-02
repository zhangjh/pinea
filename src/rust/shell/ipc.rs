//! Shell <-> Rust channel for the embedded UI webview.
//!
//! Only the shell webview calls `with_ipc_handler`; wry then injects
//! `window.ipc.postMessage`. This file provides the `window.__PINEA__` facade
//! (init script) and converts IPC messages into blocking worker commands.
//! Tab webviews never get any of this.

use super::{runtime, Shell};
use crate::browser::{self, OpenOpts, SettingsPatch};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

/// Injected into the shell webview only. Exposes `invoke(cmd, args)`
/// returning a Promise and `listen(name, cb)` where `cb` receives
/// `{ payload }`.
pub const INIT_SCRIPT: &str = r#"
(() => {
  'use strict';
  if (window.__PINEA__) return;
  const pending = new Map();
  const listeners = new Map();
  let seq = 0;
  const post = (msg) => {
    try { window.ipc.postMessage(JSON.stringify(msg)); } catch (e) {}
  };
  window.__PINEA__ = {
    invoke(cmd, args) {
      return new Promise((resolve, reject) => {
        const id = ++seq;
        pending.set(id, { resolve, reject });
        post({ id, cmd, args: args === undefined ? null : args });
      });
    },
    listen(name, cb) {
      let arr = listeners.get(name);
      if (!arr) { arr = []; listeners.set(name, arr); }
      arr.push(cb);
      return Promise.resolve(() => {
        const i = arr.indexOf(cb);
        if (i >= 0) arr.splice(i, 1);
      });
    },
    _resolve(id, ok, val) {
      const p = pending.get(id);
      if (!p) return;
      pending.delete(id);
      if (ok) p.resolve(val); else p.reject(val);
    },
    _reject(id, err) {
      const p = pending.get(id);
      if (!p) return;
      pending.delete(id);
      p.reject(err);
    },
    _emit(name, payload) {
      const arr = listeners.get(name);
      if (!arr) return;
      for (const cb of arr.slice()) {
        try { cb({ payload }); } catch (e) {}
      }
    },
  };
  // Compatibility helpers; some UI code or tests feature-detect them.
  window.__PINEA__.transformCallback = () => 0;
  window.__PINEA__.convertFileSrc = (p) => p;
})();
"#;

#[derive(serde::Deserialize)]
struct IpcRequest {
    id: serde_json::Value,
    cmd: String,
    #[serde(default)]
    args: Value,
}

/// Called on the UI thread from wry's IPC handler. The message is parsed
/// synchronously and the command runs on the blocking pool; the result is
/// pushed back into the shell webview through `__PINEA__._resolve`.
pub fn on_message(shell: &Shell, body: &str) {
    let req: IpcRequest = match serde_json::from_str(body) {
        Ok(r) => r,
        Err(_) => return,
    };
    let shell = shell.clone();
    let id = req.id;
    let cmd = req.cmd;
    let args = req.args;
    runtime::spawn_blocking(move || {
        let result = dispatch(&shell, &cmd, &args);
        let id_js = serde_json::to_string(&id).unwrap_or_else(|_| "0".into());
        let js = match result {
            Ok(val) => format!(
                "window.__PINEA__&&window.__PINEA__._resolve({id_js},true,{val})"
            ),
            Err(err) => format!(
                "window.__PINEA__&&window.__PINEA__._resolve({id_js},false,{})",
                serde_json::to_string(&err).unwrap_or_else(|_| "\"\"".into())
            ),
        };
        shell.eval("main", &js);
    });
}

fn arg<T: DeserializeOwned>(a: &Value, key: &str) -> Result<T, String> {
    match a.get(key) {
        None | Some(Value::Null) => Err(format!("missing argument `{key}`")),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| format!("invalid argument `{key}`: {e}")),
    }
}

fn arg_any<T: DeserializeOwned>(a: &Value, keys: &[&str]) -> Result<T, String> {
    for k in keys {
        if let Some(v) = a.get(*k) {
            if !v.is_null() {
                return serde_json::from_value(v.clone())
                    .map_err(|e| format!("invalid argument `{k}`: {e}"));
            }
        }
    }
    Err(format!("missing argument `{}`", keys[0]))
}

fn opt_arg<T: DeserializeOwned>(a: &Value, keys: &[&str]) -> Result<Option<T>, String> {
    for k in keys {
        if let Some(v) = a.get(*k) {
            if v.is_null() {
                return Ok(None);
            }
            return serde_json::from_value(v.clone())
                .map(Some)
                .map_err(|e| format!("invalid argument `{k}`: {e}"));
        }
    }
    Ok(None)
}

fn json<T: Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

/// Command table: the command names and argument shapes used by `ui/app.js`
/// (browsing shell, groups/workspaces, history and Chrome import, the
/// default-browser integration commands, the startup "set me as default"
/// prompt pair and the in-app update commands).
pub fn dispatch(shell: &Shell, cmd: &str, a: &Value) -> Result<Value, String> {
    let a = if a.is_null() { &Value::Null } else { a };
    match cmd {
        "get_snapshot" => json(browser::get_snapshot(shell)),
        "open_url" => {
            let url: String = arg(a, "url")?;
            let opts: Option<OpenOpts> = opt_arg(a, &["opts"])?;
            json(browser::open_url(shell, url, opts)?)
        }
        "navigate" => json(browser::navigate(shell, arg(a, "input")?)?),
        "new_tab" => json(browser::new_tab(shell)?),
        "activate_tab" => json(browser::activate_tab(shell, arg(a, "id")?)?),
        // Hover preload: build a cold tab's webview hidden so opening it only
        // has to reveal an already-loading page (bounded by loaded_cap).
        "preload_tab" => {
            let id: String = arg(a, "id")?;
            json(browser::preload_tab(shell, &id)?)
        }
        "close_tab" => json(browser::close_tab(shell, arg(a, "id")?)?),
        "delete_node" => json(browser::delete_node(shell, arg(a, "id")?)?),
        "cold_tab" => json(browser::cold_tab(shell, arg(a, "id")?)?),
        "go_back" => json(browser::go_back(shell, arg(a, "id")?)?),
        "go_forward" => json(browser::go_forward(shell, arg(a, "id")?)?),
        "reload" => json(browser::reload(shell, arg(a, "id")?)?),
        "reload_hard" => json(browser::reload_hard(shell, arg(a, "id")?)?),
        "toggle_devtools" => {
            browser::toggle_devtools(shell);
            json(())
        }
        "close_devtools" => {
            browser::close_devtools(shell);
            json(())
        }
        "open_console" => {
            browser::open_console(shell);
            json(())
        }
        "zoom_step" => {
            let id: String = arg(a, "id")?;
            let delta: f64 = arg(a, "delta")?;
            json(browser::zoom_step(shell, id, delta)?)
        }
        "zoom_shell" => json(browser::zoom_shell(shell, arg(a, "delta")?)?),
        "sync_shell_zoom" => json(browser::sync_shell_zoom(shell)?),
        // Windows: the shell webview reports the runtime's native UA/Client
        // Hints metadata once on boot (see webview::ua_hints); pure state
        // report, no return payload. No-op on other platforms.
        "report_ua_hints" => {
            super::webview::record_native_ua_hints(a);
            json(())
        }
        "toggle_pin" => json(browser::toggle_pin(shell, arg(a, "id")?)?),
        "toggle_retained" => json(browser::toggle_retained(shell, arg(a, "id")?)?),
        "create_group" => json(browser::create_group(shell, arg(a, "name")?)?),
        "rename_group" => json(browser::rename_group(shell, arg(a, "id")?, arg(a, "name")?)?),
        "delete_group" => json(browser::delete_group(shell, arg(a, "id")?)?),
        "toggle_group" => json(browser::toggle_group(shell, arg(a, "id")?)?),
        "toggle_folder" => json(browser::toggle_folder(shell, arg(a, "id")?)?),
        "archive_group" => json(browser::archive_group(shell, arg(a, "id")?)?),
        "cold_group" => json(browser::cold_group(shell, arg(a, "id")?)?),
        "move_tab" => {
            let id: String = arg(a, "id")?;
            let group_id: String = arg_any(a, &["groupId", "group_id"])?;
            let parent_id: Option<String> = opt_arg(a, &["parentId", "parent_id"])?;
            json(browser::move_tab(shell, id, group_id, parent_id)?)
        }
        "restore_archived" => json(browser::restore_archived(shell, arg(a, "id")?)?),
        "open_archived" => json(browser::open_archived(shell, arg(a, "id")?)?),
        "create_workspace" => json(browser::create_workspace(shell, arg(a, "name")?)?),
        "open_incognito" => {
            let url: Option<String> = opt_arg(a, &["url"])?;
            json(browser::open_incognito(shell, url)?)
        }
        "close_incognito" => json(browser::close_incognito(shell)?),
        "switch_workspace" => json(browser::switch_workspace(shell, arg(a, "id")?)?),
        "rename_workspace" => {
            json(browser::rename_workspace(shell, arg(a, "id")?, arg(a, "name")?)?)
        }
        "delete_workspace" => json(browser::delete_workspace(shell, arg(a, "id")?)?),
        "update_settings" => {
            let patch: SettingsPatch = arg(a, "patch")?;
            json(browser::update_settings(shell, patch)?)
        }
        "default_browser_status" => json(super::defaultbrowser::status()),
        "set_default_browser" => json(super::defaultbrowser::set_default()?),
        "default_browser_nag" => json(serde_json::json!({
            "show": super::defaultbrowser::nag_pending(shell)
        })),
        "dismiss_default_browser_nag" => {
            super::defaultbrowser::dismiss_nag(shell);
            json(())
        }
        // 应用内更新：检查 / 当前状态 / 重启并替换安装包。
        "update_status" => json(crate::update::status()),
        "update_check" => json(crate::update::check(shell)?),
        "update_apply" => {
            crate::update::apply_and_restart(shell)?;
            json(())
        }
        // 下载：选保存目录（原生文件夹对话框）、打开已下载文件 / 定位所在文件夹。
        "pick_download_dir" => json(browser::pick_download_dir(shell)?),
        "open_download" => {
            browser::open_download_path(&arg::<String>(a, "path")?, false)?;
            json(())
        }
        "reveal_download" => {
            browser::open_download_path(&arg::<String>(a, "path")?, true)?;
            json(())
        }
        "pause_download" => {
            crate::download_ctl::pause(shell, arg(a, "id")?)?;
            json(())
        }
        "resume_download" => {
            crate::download_ctl::resume(shell, arg(a, "id")?)?;
            json(())
        }
        "cancel_download" => {
            crate::download_ctl::cancel(shell, arg(a, "id")?)?;
            json(())
        }
        "add_whitelist" => json(browser::add_whitelist(shell, arg(a, "domain")?)?),
        "remove_whitelist" => json(browser::remove_whitelist(shell, arg(a, "domain")?)?),
        "set_sidebar" => json(browser::set_sidebar(shell, arg(a, "collapsed")?)?),
        "set_overlay" => {
            browser::set_overlay(shell, arg(a, "open")?);
            json(())
        },
        "search" => json(browser::search(shell, arg(a, "query")?)),
        "history_list" => {
            let query: Option<String> = opt_arg(a, &["query"])?;
            let offset: Option<i64> = opt_arg(a, &["offset"])?;
            let limit: Option<i64> = opt_arg(a, &["limit"])?;
            json(browser::history_list(shell, query, offset, limit)?)
        }
        "history_delete" => json(browser::history_delete(shell, arg(a, "ids")?)?),
        "history_clear" => json(browser::history_clear(shell)?),
        "clear_browsing_data" => {
            let cache: bool = opt_arg(a, &["cache"])?.unwrap_or(false);
            let site_data: bool = opt_arg(a, &["siteData", "site_data"])?.unwrap_or(false);
            let history: bool = opt_arg(a, &["history"])?.unwrap_or(false);
            let agent_tasks: bool = opt_arg(a, &["agentTasks", "agent_tasks"])?.unwrap_or(false);
            let since_ms: Option<i64> = opt_arg(a, &["sinceMs", "since_ms"])?;
            json(crate::cache::clear_manual(
                shell, cache, site_data, history, agent_tasks, since_ms,
            )?)
        }
        // 一次性导入本机 Chrome 书签与历史（P0-1）。
        "chrome_import_probe" => json(browser::chrome_import_probe()),
        "chrome_import_run" => json(browser::chrome_import_run(shell)?),
        "chrome_import_html" => json(browser::chrome_import_html(shell, arg(a, "html")?)?),
        "open_full_disk_access" => json(browser::open_full_disk_access()?),
        "restore_closed" => json(browser::restore_closed(shell, arg(a, "id")?)?),
        "find_in_page" => {
            let id: String = arg(a, "id")?;
            let query: String = arg(a, "query")?;
            let forward: bool = arg(a, "forward")?;
            json(browser::find_in_page(shell, id, query, forward)?)
        }
        "clear_find" => json(browser::clear_find(shell, arg(a, "id")?)?),
        "answer_permission" => {
            let token: String = arg(a, "token")?;
            let allow: bool = arg(a, "allow")?;
            json(crate::perm::answer_permission(shell, token, allow)?)
        }
        "menu_action" => {
            let id: String = arg(a, "id")?;
            crate::handle_menu(shell, &id);
            json(())
        }
        "window_ctl" => {
            let action: String = arg(a, "action")?;
            super::window::window_ctl(shell, &action);
            json(())
        }
        // ---- 内置密码保险库（P1-6） ----
        "vault_status" => json(crate::vault::status(shell)),
        "vault_setup" => {
            let password: String = arg(a, "password")?;
            let recovery = crate::vault::cmd_setup(shell, &password)?;
            json(serde_json::json!({
                "recoveryCode": recovery,
                "status": crate::vault::status(shell)
            }))
        }
        "vault_unlock" => {
            let password: String = arg(a, "password")?;
            json(crate::vault::cmd_unlock(shell, &password)?)
        }
        "vault_unlock_recovery" => {
            let code: String = arg(a, "code")?;
            json(crate::vault::cmd_unlock_recovery(shell, &code)?)
        }
        "vault_unlock_os" => json(crate::vault::cmd_unlock_os(shell)?),
        "vault_lock" => json(crate::vault::cmd_lock(shell)),
        "vault_list" => json(crate::vault::cmd_list(shell)?),
        "vault_save_entry" => {
            let entry: crate::vault::EntryDraft = arg(a, "entry")?;
            json(crate::vault::cmd_save_entry(shell, entry)?)
        }
        "vault_delete_entry" => {
            let id: String = arg(a, "id")?;
            crate::vault::cmd_delete_entry(shell, &id)?;
            json(())
        }
        "vault_totp_code" => {
            let id: String = arg(a, "id")?;
            json(crate::vault::cmd_totp(shell, &id)?)
        }
        "vault_generate_password" => {
            let length: Option<usize> = opt_arg(a, &["length"])?;
            let upper: Option<bool> = opt_arg(a, &["upper"])?;
            let lower: Option<bool> = opt_arg(a, &["lower"])?;
            let digits: Option<bool> = opt_arg(a, &["digits"])?;
            let symbols: Option<bool> = opt_arg(a, &["symbols"])?;
            json(crate::vault::cmd_generate_password(
                length.unwrap_or(20),
                upper.unwrap_or(true),
                lower.unwrap_or(true),
                digits.unwrap_or(true),
                symbols.unwrap_or(true),
            )?)
        }
        "vault_set_auto_lock" => {
            let minutes: u32 = arg(a, "minutes")?;
            json(crate::vault::cmd_set_auto_lock(shell, minutes))
        }
        "vault_change_password" => {
            let old: String = arg(a, "old")?;
            let new: String = arg(a, "new")?;
            json(crate::vault::cmd_change_password(shell, &old, &new)?)
        }
        "vault_regenerate_recovery" => json(serde_json::json!({
            "recoveryCode": crate::vault::cmd_regenerate_recovery(shell)?
        })),
        "vault_os_enable" => json(crate::vault::cmd_os_enable(shell)?),
        "vault_os_disable" => json(crate::vault::cmd_os_disable(shell)?),
        "vault_export" => {
            let passphrase: String = arg(a, "passphrase")?;
            json(serde_json::json!({
                "path": crate::vault::cmd_export(shell, &passphrase)?
            }))
        }
        "vault_import" => {
            let content: String = arg(a, "content")?;
            let passphrase: Option<String> = opt_arg(a, &["passphrase"])?;
            json(crate::vault::cmd_import(shell, &content, passphrase.as_deref())?)
        }
        "vault_fill_active" => json(serde_json::json!({
            "count": crate::vault::autofill::cmd_fill_active(shell)?
        })),
        "vault_save_prompt_answer" => {
            let token: String = arg(a, "token")?;
            let action: String = arg(a, "action")?;
            crate::vault::autofill::cmd_save_prompt_answer(shell, &token, &action)?;
            json(())
        }
        // ---- WebDAV 同步（design.md §8） ----
        "sync_status" => json(crate::sync::status(shell)),
        "sync_test_connection" => {
            crate::sync::cmd_test_connection(
                arg(a, "baseUrl")?,
                arg(a, "username")?,
                arg(a, "password")?,
            )?;
            json(())
        }
        "sync_configure" => json(crate::sync::cmd_configure_and_unlock(
            shell,
            arg(a, "preset")?,
            arg(a, "baseUrl")?,
            arg(a, "username")?,
            arg(a, "davPassword")?,
            arg(a, "masterPassword")?,
            opt_arg(a, &["recoveryCode"])?,
            opt_arg(a, &["historyEnabled"])?.unwrap_or(false),
        )?),
        "sync_unlock" => json(crate::sync::cmd_unlock(shell, arg(a, "masterPassword")?)?),
        "sync_now" => json(crate::sync::sync_now(shell)?),
        "sync_lock" => json(crate::sync::cmd_lock(shell)),
        "sync_set_history" => {
            json(crate::sync::cmd_set_history(shell, arg(a, "enabled")?))
        }
        // ---- AI 通道（P1-1）：BYOK OpenAI 兼容，流式 SSE ----
        "ai_status" => json(crate::ai::status(shell)),
        "ai_save_config" => {
            let patch: crate::ai::AiConfigPatch = arg(a, "patch")?;
            json(crate::ai::save_config(shell, patch)?)
        }
        "ai_save_key" => {
            let key: String = arg(a, "key")?;
            json(crate::ai::save_key(shell, &key)?)
        }
        "ai_clear_key" => json(crate::ai::clear_key(shell)?),
        "ai_chat" => {
            let stream_id: String = arg(a, "streamId")?;
            let messages: Vec<crate::ai::ChatMessage> = arg(a, "messages")?;
            let feature: Option<String> = opt_arg(a, &["feature"])?;
            json(crate::ai::chat(
                shell,
                &stream_id,
                messages,
                feature.as_deref().unwrap_or("chat"),
            )?)
        }
        "ai_test_connection" => {
            let stream_id: String = arg(a, "streamId")?;
            let over = crate::ai::TestConnection {
                key: opt_arg(a, &["key"])?,
                base_url: opt_arg(a, &["baseUrl", "base_url"])?,
                model: opt_arg(a, &["model"])?,
            };
            json(crate::ai::test_connection(shell, &stream_id, over)?)
        }
        // ---- 页面理解（P1-3）：正文/表格提取、引用定位、表格导出、面板布局 ----
        "ai_page_extract" => {
            let tab_id: Option<String> = opt_arg(a, &["tabId", "tab_id"])?;
            json(crate::page_ai::extract(shell, tab_id)?)
        }
        "ai_page_tables" => {
            let tab_id: Option<String> = opt_arg(a, &["tabId", "tab_id"])?;
            let tables = crate::page_ai::tables(shell, tab_id)?;
            json(serde_json::json!({ "tables": tables }))
        }
        "ai_page_reveal" => {
            let tab_id: Option<String> = opt_arg(a, &["tabId", "tab_id"])?;
            let block_id: String = arg(a, "blockId")?;
            crate::page_ai::reveal(shell, tab_id, block_id)?;
            json(())
        }
        "ai_export_table" => {
            let tab_id: Option<String> = opt_arg(a, &["tabId", "tab_id"])?;
            let table_id: String = arg(a, "tableId")?;
            let path = crate::page_ai::export_table(shell, tab_id, table_id)?;
            json(serde_json::json!({ "path": path }))
        }
        "set_ai_panel" => {
            let open: bool = arg(a, "open")?;
            let width: Option<f64> = opt_arg(a, &["width"])?;
            crate::page_ai::set_panel(shell, open, width);
            json(())
        }
        // ---- 任务代理（P1-2）：单标签观察-规划-执行-校验循环 ----
        "ai_agent_start" => {
            let goal: String = arg(a, "goal")?;
            let tab_id: Option<String> = opt_arg(a, &["tabId", "tab_id"])?;
            // 续跑上下文（任务中断/结束后用户在输入框继续）；解析失败按新任务处理。
            let resume = a
                .get("resume")
                .and_then(|v| serde_json::from_value::<crate::agent::Resume>(v.clone()).ok());
            json(crate::agent::start(shell, goal, tab_id, resume)?)
        }
        "ai_agent_confirm" => {
            let task_id: String = arg(a, "taskId")?;
            let decision: String = arg(a, "decision")?;
            crate::agent::confirm(shell, &task_id, &decision)?;
            json(())
        }
        "ai_agent_cancel" => {
            let task_id: Option<String> = opt_arg(a, &["taskId", "task_id"])?;
            crate::agent::cancel(shell, task_id)?;
            json(())
        }
        "ai_agent_tasks" => {
            let tab_id: Option<String> = opt_arg(a, &["tabId", "tab_id"])?;
            json(crate::agent::list_tasks(shell, tab_id.as_deref())?)
        }
        "ai_agent_task_detail" => {
            let task_id: String = arg(a, "taskId")?;
            json(crate::agent::task_detail(shell, &task_id)?)
        }
        other => Err(format!("unknown command: {other}")),
    }
}
