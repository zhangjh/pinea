//! 密码自动填充与保存提示。
//!
//! 页面侧注入脚本（`VAULT_JS`）只负责识别表单、展示下拉、回传凭据候选与
//! 登录成功信号；所有「该给哪些密码」的决定都在 Rust 侧按标签实际 URL 判定，
//! 页面自报的域名一律不信任。跨域 iframe、多步登录等识别失败场景走
//! `cmd_fill_active` 手动填充兜底。

use super::{
    domain_matches, emit_changed, normalize_site, CredCandidate, EntryDraft, PendingSave,
};
use crate::browser;
use crate::shell::{runtime, Shell};
use serde::Deserialize;
use zeroize::Zeroizing;

const CANDIDATE_TTL_MS: i64 = 120_000;
/// 页面内提示在跨文档跳转（如 SSO 登录后 `location.replace`）时会随旧文档销毁，
/// 新文档加载后在这个时间窗内重新展示同一待确认项。
const REPLAY_TTL_MS: i64 = 120_000;

#[derive(Deserialize, Default)]
struct VaultBridgeMsg {
    #[serde(default)]
    t: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    u: String,
    #[serde(default)]
    p: String,
    #[serde(default)]
    hp: bool,
    #[serde(default)]
    eid: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    action: String,
}

fn valid_req_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// 标签当前主框架地址与主机（只信 Rust 侧记录的 current_url，不读页面自报）。
fn tab_site(shell: &Shell, tab_id: &str) -> Option<(String, String, String)> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let rt = core.tabs.get(tab_id)?;
    if rt.incognito {
        return None;
    }
    let u = url::Url::parse(&rt.current_url).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let origin = u.origin().ascii_serialization();
    Some((rt.current_url.clone(), origin, host))
}

fn answer_page(shell: &Shell, tab_id: &str, id: &str, payload: serde_json::Value) {
    let js = format!(
        "window.__qzVault && window.__qzVault.receive && window.__qzVault.receive({}, {})",
        serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into()),
        payload
    );
    browser::eval_in_tab(shell, tab_id, &js);
}

/// `pinea-bridge://vault?d={...}` 入口（由 `browser::handle_bridge` 转发）。
pub fn handle_bridge(shell: &Shell, tab_id: &str, u: &url::Url) {
    let Some(raw) = u
        .query_pairs()
        .find(|(k, _)| k == "d")
        .map(|(_, v)| v.to_string())
    else {
        return;
    };
    let Ok(msg) = serde_json::from_str::<VaultBridgeMsg>(&raw) else {
        return;
    };
    let Some((_url, _origin, host)) = tab_site(shell, tab_id) else {
        return;
    };
    match msg.t.as_str() {
        "q" => handle_query(shell, tab_id, &msg, &host),
        "unlock" => handle_unlock_request(shell, tab_id, msg.id, host),
        "cred" => {
            store_cred(shell, tab_id, &host, &msg);
        }
        // 跨文档带过来的凭据（sessionStorage 中转）：新文档无可见密码框即视为登录完成。
        "landed" => {
            if store_cred(shell, tab_id, &host, &msg) && !msg.hp {
                maybe_prompt_save(shell, tab_id);
            }
        }
        "loaded" => {
            if !msg.hp {
                maybe_prompt_save(shell, tab_id);
            }
        }
        "login-ok" => maybe_prompt_save(shell, tab_id),
        "save" => handle_save_action(shell, tab_id, &host, &msg),
        "used" => {
            if !valid_req_id(&msg.eid) {
                return;
            }
            let st = shell.state();
            let mut core = st.0.lock().unwrap();
            let ok = core
                .vault
                .list_entries()
                .map(|list| {
                    list.iter()
                        .any(|e| e.id == msg.eid && domain_matches(&e.domain, &host))
                })
                .unwrap_or(false);
            if ok {
                core.vault.touch_entry(&msg.eid);
            }
        }
        _ => {}
    }
}

fn handle_query(shell: &Shell, tab_id: &str, msg: &VaultBridgeMsg, host: &str) {
    if !valid_req_id(&msg.id) {
        return;
    }
    let (initialized, unlocked, os_unlock, entries) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let status = core.vault.status();
        let entries = if status.unlocked {
            core.vault.entries_for_host(host).unwrap_or_default()
        } else {
            Vec::new()
        };
        (status.initialized, status.unlocked, status.os_unlock, entries)
    };
    let payload = serde_json::json!({
        "initialized": initialized,
        "locked": initialized && !unlocked,
        "osUnlock": os_unlock,
        "entries": entries,
    });
    answer_page(shell, tab_id, &msg.id, payload);
}

fn handle_unlock_request(shell: &Shell, tab_id: &str, id: String, host: String) {
    if !valid_req_id(&id) {
        return;
    }
    let s = shell.clone();
    let tab_id = tab_id.to_string();
    runtime::spawn_blocking(move || {
        let status = crate::vault::status(&s);
        if !status.initialized {
            answer_page(
                &s,
                &tab_id,
                &id,
                serde_json::json!({ "initialized": false, "locked": false, "entries": [] }),
            );
            return;
        }
        let mut unlocked_now = false;
        if status.unlocked {
            unlocked_now = true;
        } else if status.os_unlock {
            if crate::vault::try_os_unlock(&s).is_ok() {
                unlocked_now = true;
            }
        }
        if unlocked_now {
            let entries = {
                let st = s.state();
                let mut core = st.0.lock().unwrap();
                core.vault.entries_for_host(&host).unwrap_or_default()
            };
            answer_page(
                &s,
                &tab_id,
                &id,
                serde_json::json!({
                    "initialized": true,
                    "locked": false,
                    "osUnlock": status.os_unlock,
                    "entries": entries,
                }),
            );
        } else {
            // 系统解锁不可用/失败：收起页面下拉，打开外壳保险库解锁界面。
            answer_page(
                &s,
                &tab_id,
                &id,
                serde_json::json!({ "closed": true, "entries": [] }),
            );
            s.emit(
                "vault-unlock-request",
                serde_json::json!({ "host": host }),
            );
        }
    });
}

fn store_cred(shell: &Shell, tab_id: &str, host: &str, msg: &VaultBridgeMsg) -> bool {
    let username = msg.u.trim().to_string();
    let password = msg.p.clone();
    if password.is_empty() || password.len() > 1024 || username.len() > 320 {
        return false;
    }
    let (origin, normalized_host) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let Some(rt) = core.tabs.get(tab_id) else {
            return false;
        };
        let Ok(u) = url::Url::parse(&rt.current_url) else {
            return false;
        };
        (u.origin().ascii_serialization(), host.to_string())
    };
    let now = crate::db::now_ms();
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        // 保险库必须已初始化；未创建保险库时不收集凭据。
        if !core.vault.status().initialized {
            return false;
        }
        core.vault.candidates.insert(
            tab_id.to_string(),
            CredCandidate {
                origin,
                host: normalized_host,
                username,
                password: Zeroizing::new(password),
                at: now,
            },
        );
    }
    true
}

/// 页面登录后报告（或新文档加载完成）时触发保存/更新提示。
pub fn maybe_prompt_save(shell: &Shell, tab_id: &str) {
    let now = crate::db::now_ms();
    let prepared = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core.tabs.get(tab_id).map(|t| t.incognito).unwrap_or(true) {
            return;
        }
        let Some(c) = core.vault.candidates.get(tab_id).cloned() else {
            return;
        };
        if now - c.at > CANDIDATE_TTL_MS || c.password.is_empty() {
            core.vault.candidates.remove(tab_id);
            return;
        }
        let domain = match normalize_site(&c.host) {
            Ok(d) => d,
            Err(_) => {
                core.vault.candidates.remove(tab_id);
                return;
            }
        };
        let unlocked = core.vault.is_unlocked();
        let existing = if unlocked {
            core.vault.find_entry(&domain, &c.username).ok().flatten()
        } else {
            None
        };
        if let Some(ref e) = existing {
            if e.password == *c.password {
                core.vault.candidates.remove(tab_id);
                return;
            }
        }
        let status = core.vault.status();
        let prompt_host = tab_host(&core, tab_id).unwrap_or_else(|| c.host.clone());
        // 同一标签同站点的旧待确认项：提示可能已随上一次页面跳转销毁（跨域 SSO
        // 登录成功后 `location.replace` 会整个换掉文档），这里用本次输入的密码
        // 刷新它并重新展示，而不是静默丢弃导致之后再登录也弹不出来。
        let reuse = core
            .vault
            .pending_saves
            .iter()
            .filter(|(_, p)| p.tab_id == tab_id && p.host == c.host && p.username == c.username)
            .max_by_key(|(_, p)| p.at)
            .map(|(k, _)| k.clone());
        let token = if let Some(token) = reuse {
            if let Some(p) = core.vault.pending_saves.get_mut(&token) {
                p.origin = c.origin.clone();
                p.password = c.password.clone();
                p.at = now;
                p.prompt_host = prompt_host;
            }
            token
        } else {
            let token = crate::db::new_id("vs");
            let pending = PendingSave {
                tab_id: tab_id.to_string(),
                origin: c.origin.clone(),
                host: c.host.clone(),
                username: c.username.clone(),
                password: c.password.clone(),
                at: now,
                prompt_host,
            };
            core.vault.pending_saves.insert(token.clone(), pending);
            token
        };
        core.vault.candidates.remove(tab_id);
        let payload = serde_json::json!({
            "token": token,
            "mode": if existing.is_some() { "update" } else { "save" },
            "origin": c.origin,
            "host": c.host,
            "username": c.username,
            "locked": !unlocked,
            "canOsUnlock": status.os_unlock,
        });
        (payload, tab_id.to_string())
    };
    let (payload, target_tab) = prepared;
    show_prompt(shell, &target_tab, &payload);
}

/// 标签当前文档主机（只取 Rust 侧记录的地址）。
fn tab_host(core: &crate::browser::Core, tab_id: &str) -> Option<String> {
    core.tabs
        .get(tab_id)
        .and_then(|t| url::Url::parse(&t.current_url).ok())
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

fn show_prompt(shell: &Shell, tab_id: &str, payload: &serde_json::Value) {
    if let Ok(payload) = serde_json::to_string(payload) {
        browser::eval_in_tab(
            shell,
            tab_id,
            &format!(
                "window.__qzVault && window.__qzVault.showSave && window.__qzVault.showSave({})",
                payload
            ),
        );
    }
}

/// 标签加载完成时调用：存在刚输入过的凭据候选时让页面回报表单状态；
/// 存在待确认的保存提示时在新文档里重新展示（提示卡随旧文档销毁后补回来）。
pub fn on_tab_loaded(shell: &Shell, tab_id: &str) {
    let now = crate::db::now_ms();
    let (want, replay) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core.tabs.get(tab_id).map(|t| t.incognito).unwrap_or(true) {
            return;
        }
        let want = core
            .vault
            .candidates
            .get(tab_id)
            .map(|c| now - c.at <= CANDIDATE_TTL_MS)
            .unwrap_or(false);
        let mut replay = None;
        if let Some(host) = tab_host(&core, tab_id) {
            let token = core
                .vault
                .pending_saves
                .iter()
                .filter(|(_, p)| p.tab_id == tab_id && now - p.at <= REPLAY_TTL_MS)
                .max_by_key(|(_, p)| p.at)
                .map(|(k, _)| k.clone());
            if let Some(token) = token {
                let status = core.vault.status();
                let pending = core.vault.pending_saves.get(&token).cloned();
                if let Some(p) = pending {
                    let domain = normalize_site(&p.host).unwrap_or_default();
                    let update = status.unlocked
                        && core
                            .vault
                            .find_entry(&domain, &p.username)
                            .ok()
                            .flatten()
                            .is_some();
                    if let Some(item) = core.vault.pending_saves.get_mut(&token) {
                        item.prompt_host = host;
                    }
                    replay = Some(serde_json::json!({
                        "token": token,
                        "mode": if update { "update" } else { "save" },
                        "origin": p.origin,
                        "host": p.host,
                        "username": p.username,
                        "locked": !status.unlocked,
                        "canOsUnlock": status.os_unlock,
                    }));
                }
            }
        }
        (want, replay)
    };
    if let Some(payload) = replay {
        show_prompt(shell, tab_id, &payload);
    } else if want {
        browser::eval_in_tab(
            shell,
            tab_id,
            "window.__qzVault && window.__qzVault.reportAfterLoad && window.__qzVault.reportAfterLoad()",
        );
    }
}

/// 清理过期的候选与待确认保存（由 `vault::tick` 调用）。
pub fn prune_stale(shell: &Shell) {
    let now = crate::db::now_ms();
    let st = shell.state();
    let mut core = st.0.lock().unwrap();
    core.vault
        .candidates
        .retain(|_, c| now - c.at <= CANDIDATE_TTL_MS);
    core.vault.pending_saves.retain(|_, p| now - p.at <= 10 * 60_000);
}

/// 校验 token 属于该标签、且来自展示提示的那个文档（主机一致），
/// 防止跨站伪造保存回复；跨域跳转后 `prompt_host` 会随重放更新到新文档。
fn token_matches(shell: &Shell, tab_id: &str, host: &str, token: &str) -> bool {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    core.vault
        .pending_saves
        .get(token)
        .map(|p| p.tab_id == tab_id && p.prompt_host == host)
        .unwrap_or(false)
}

/// 页面右上角保存提示的回调（`pinea-bridge://vault` 的 `save` 消息）。
/// `save`/`dismiss` 直接处理；`unlock` 先尝试系统免密解锁，不行再打开外壳解锁界面，
/// 解锁后由外壳调用 `cmd_save_prompt_answer` 完成保存。
fn handle_save_action(shell: &Shell, tab_id: &str, host: &str, msg: &VaultBridgeMsg) {
    if !valid_req_id(&msg.token) {
        return;
    }
    let action = msg.action.as_str();
    if !matches!(action, "save" | "dismiss" | "unlock") {
        return;
    }
    if !token_matches(shell, tab_id, host, &msg.token) {
        return;
    }
    if action == "dismiss" {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core
            .vault
            .pending_saves
            .get(&msg.token)
            .map(|p| p.tab_id == tab_id && p.prompt_host == host)
            .unwrap_or(false)
        {
            core.vault.pending_saves.remove(&msg.token);
        }
        return;
    }
    let s = shell.clone();
    let tab_id = tab_id.to_string();
    let host = host.to_string();
    let token = msg.token.clone();
    let action = action.to_string();
    runtime::spawn_blocking(move || {
        let eval_res = |res: serde_json::Value| {
            let Ok(tok) = serde_json::to_string(&token) else {
                return;
            };
            let Ok(body) = serde_json::to_string(&res) else {
                return;
            };
            browser::eval_in_tab(
                &s,
                &tab_id,
                &format!(
                    "window.__qzVault && window.__qzVault.saveResult && window.__qzVault.saveResult({}, {})",
                    tok, body
                ),
            );
        };
        if action == "save" {
            match complete_save(&s, &token) {
                Ok((updated, _, _, _)) => eval_res(serde_json::json!({
                    "ok": true, "done": true, "updated": updated,
                })),
                Err(e) => {
                    let locked = e == "保险库已锁定";
                    eval_res(serde_json::json!({
                        "ok": false,
                        "locked": locked,
                        "msg": if locked { "" } else { e.as_str() },
                    }));
                }
            }
            return;
        }
        // action == "unlock"
        let already = crate::vault::status(&s).unlocked;
        if !already {
            let os_unlock = crate::vault::status(&s).os_unlock;
            if os_unlock && crate::vault::try_os_unlock(&s).is_ok() {
                match complete_save(&s, &token) {
                    Ok((updated, _, _, _)) => eval_res(serde_json::json!({
                        "ok": true, "done": true, "updated": updated,
                    })),
                    Err(e) => eval_res(serde_json::json!({
                        "ok": false, "locked": true, "msg": e,
                    })),
                }
                return;
            }
            // 系统免密不可用/未通过：交回外壳解锁界面（用户主动取消则保留页面提示可重试）。
            eval_res(serde_json::json!({
                "ok": false, "locked": true, "msg": "",
            }));
            s.emit(
                "vault-unlock-request",
                serde_json::json!({ "host": host, "saveToken": token }),
            );
            return;
        }
        match complete_save(&s, &token) {
            Ok((updated, _, _, _)) => eval_res(serde_json::json!({
                "ok": true, "done": true, "updated": updated,
            })),
            Err(e) => eval_res(serde_json::json!({
                "ok": false, "locked": true, "msg": e,
            })),
        }
    });
}

/// 把待确认保存写入保险库，返回 (是否更新, 域名, 用户名展示文本, tab_id)。
fn complete_save(
    shell: &Shell,
    token: &str,
) -> Result<(bool, String, String, String), String> {
    let pending = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if !core.vault.is_unlocked() {
            return Err("保险库已锁定".into());
        }
        let Some(p) = core.vault.pending_saves.get(token).cloned() else {
            return Err("保存提示已过期".into());
        };
        core.vault.pending_saves.remove(token);
        p
    };
    let domain = normalize_site(&pending.host)?;
    let username = pending.username.clone();
    let updated = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let existing = core.vault.find_entry(&domain, &pending.username)?;
        if let Some(e) = existing {
            if e.password == *pending.password {
                false
            } else {
                let draft = EntryDraft {
                    id: Some(e.id),
                    domain: e.domain,
                    url: if e.url.is_empty() {
                        pending.origin.clone()
                    } else {
                        e.url
                    },
                    title: e.title,
                    username: pending.username.clone(),
                    password: pending.password.to_string(),
                    totp: e.totp,
                    notes: e.notes,
                };
                core.vault.save_entry(&draft)?;
                true
            }
        } else {
            let draft = EntryDraft {
                id: None,
                domain: domain.clone(),
                url: pending.origin.clone(),
                title: domain.clone(),
                username: pending.username.clone(),
                password: pending.password.to_string(),
                totp: String::new(),
                notes: String::new(),
            };
            core.vault.save_entry(&draft)?;
            false
        }
    };
    emit_changed(shell);
    let username = if username.is_empty() {
        "（无用户名）".into()
    } else {
        username
    };
    Ok((updated, domain, username, pending.tab_id))
}

/// 外壳解锁完成后的保存回复（保存/丢弃待确认凭据）。
pub fn cmd_save_prompt_answer(shell: &Shell, token: &str, action: &str) -> Result<(), String> {
    if action == "dismiss" {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.pending_saves.remove(token);
        return Ok(());
    }
    if action != "save" {
        return Err("未知操作".into());
    }
    let (updated, domain, username, tab_id) = complete_save(shell, token)?;
    if let Ok(tok) = serde_json::to_string(token) {
        browser::eval_in_tab(
            shell,
            &tab_id,
            &format!(
                "window.__qzVault && window.__qzVault.saveResult && window.__qzVault.saveResult({}, {{\"ok\":true,\"done\":true,\"hideNow\":true}})",
                tok
            ),
        );
    }
    browser::emit_toast(
        shell,
        "success",
        if updated { "已更新密码" } else { "已保存密码" },
        &format!("{} · {}", domain, username),
    );
    Ok(())
}

/// 手动填充兜底：把当前标签同域名的第一条密码填进页面登录表单。
/// 无痕工作区、非 http(s) 页面拒绝；未解锁且绑定系统钥匙串时会先尝试系统解锁。
pub fn cmd_fill_active(shell: &Shell) -> Result<usize, String> {
    let (tab_id, host, unlocked) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let Some(id) = core.active_id() else {
            return Err("没有打开的页面".into());
        };
        let Some(rt) = core.tabs.get(&id) else {
            return Err("没有打开的页面".into());
        };
        if rt.incognito {
            return Err("无痕工作区不提供自动填充".into());
        }
        let u = url::Url::parse(&rt.current_url).map_err(|_| "当前页面地址无效".to_string())?;
        if u.scheme() != "http" && u.scheme() != "https" {
            return Err("当前页面不支持自动填充".into());
        }
        let host = u.host_str().unwrap_or("").to_ascii_lowercase();
        if host.is_empty() {
            return Err("当前页面地址无效".into());
        }
        (id, host, core.vault.is_unlocked())
    };
    if !unlocked {
        let status = crate::vault::status(shell);
        if status.os_unlock {
            crate::vault::try_os_unlock(shell)?;
        } else {
            return Err("保险库已锁定，请先解锁".into());
        }
    }
    let entries = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.entries_for_host(&host)?
    };
    if entries.is_empty() {
        return Err("没有找到匹配当前网站的密码".into());
    }
    if let Some(first) = entries.first() {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.touch_entry(&first.id);
    }
    let json = serde_json::to_string(&entries).map_err(|e| e.to_string())?;
    browser::eval_in_tab(
        shell,
        &tab_id,
        &format!("window.__qzVault && window.__qzVault.fillNow && window.__qzVault.fillNow({json})"),
    );
    Ok(entries.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_id_validation() {
        assert!(valid_req_id("q1_abc-2"));
        assert!(!valid_req_id(""));
        assert!(!valid_req_id("a b"));
        assert!(!valid_req_id(&"x".repeat(60)));
    }
}

/// 页面侧注入脚本（document-start，仅主框架、仅非无痕标签）。
pub const VAULT_JS: &str = include_str!("autofill.js");
