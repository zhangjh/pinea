//! 密码自动填充与保存提示。
//!
//! 页面侧注入脚本（`VAULT_JS`）只负责识别表单、展示下拉、回传凭据候选与
//! 登录成功信号；所有「该给哪些密码」的决定都在 Rust 侧按标签实际 URL 判定，
//! 页面自报的域名一律不信任。跨域 iframe、多步登录等识别失败场景走
//! `cmd_fill_active` 手动填充兜底。

use super::{
    domain_matches, emit_changed, normalize_site, CredCandidate, EntryDraft, PendingSave,
    SavePromptEvent,
};
use crate::browser;
use crate::shell::{runtime, Shell};
use serde::Deserialize;
use zeroize::Zeroizing;

const CANDIDATE_TTL_MS: i64 = 120_000;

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
        if core
            .vault
            .pending_saves
            .values()
            .any(|p| p.tab_id == tab_id && p.host == c.host && p.username == c.username)
        {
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
        let token = crate::db::new_id("vs");
        let pending = PendingSave {
            tab_id: tab_id.to_string(),
            origin: c.origin.clone(),
            host: c.host.clone(),
            username: c.username.clone(),
            password: c.password.clone(),
            at: now,
        };
        core.vault.pending_saves.insert(token.clone(), pending);
        core.vault.candidates.remove(tab_id);
        (
            SavePromptEvent {
                token,
                tab_id: tab_id.to_string(),
                origin: c.origin.clone(),
                host: c.host.clone(),
                username: c.username.clone(),
                mode: if existing.is_some() {
                    "update".into()
                } else {
                    "save".into()
                },
                locked: !unlocked,
                can_os_unlock: status.os_unlock,
            },
            c,
        )
    };
    let _ = prepared.1;
    shell.emit("vault-save-request", prepared.0);
}

/// 标签加载完成时调用：只有存在刚输入过的凭据候选时才让页面回报表单状态。
pub fn on_tab_loaded(shell: &Shell, tab_id: &str) {
    let now = crate::db::now_ms();
    let want = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.tabs.get(tab_id).map(|t| t.incognito).unwrap_or(true) {
            false
        } else {
            core.vault
                .candidates
                .get(tab_id)
                .map(|c| now - c.at <= CANDIDATE_TTL_MS)
                .unwrap_or(false)
        }
    };
    if want {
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

/// 外壳保存提示的回复。
pub fn cmd_save_prompt_answer(
    shell: &Shell,
    token: &str,
    action: &str,
    password: Option<&str>,
) -> Result<(), String> {
    if crate::vault::status(shell).unlocked == false && action == "save" {
        // 锁定时先尝试解锁（主密码在提示框里输入）；失败则保留待确认项。
        if let Some(pw) = password {
            crate::vault::cmd_unlock(shell, pw)?;
        } else {
            return Err("保险库已锁定，请先解锁再保存".into());
        }
    }
    let pending = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let Some(p) = core.vault.pending_saves.get(token).cloned() else {
            return Err("保存提示已过期".into());
        };
        if action == "dismiss" {
            core.vault.pending_saves.remove(token);
            return Ok(());
        }
        if action != "save" {
            return Err("未知操作".into());
        }
        if !core.vault.is_unlocked() {
            return Err("保险库已锁定".into());
        }
        core.vault.pending_saves.remove(token);
        p
    };
    let domain = normalize_site(&pending.host)?;
    let (view, updated) = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        let existing = core.vault.find_entry(&domain, &pending.username)?;
        if let Some(e) = existing {
            if e.password == *pending.password {
                return Ok(());
            }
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
            let v = core.vault.save_entry(&draft)?;
            (v, true)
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
            let v = core.vault.save_entry(&draft)?;
            (v, false)
        }
    };
    emit_changed(shell);
    browser::emit_toast(
        shell,
        "success",
        if updated { "已更新密码" } else { "已保存密码" },
        &format!(
            "{} · {}",
            view.domain,
            if view.username.is_empty() {
                "（无用户名）"
            } else {
                &view.username
            }
        ),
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
pub const VAULT_JS: &str = r##"
(() => {
  'use strict';
  try { if (window.top !== window) return; } catch (e) { return; }
  if (window.__qzVault) return;
  try { if (!/^https?:$/.test(location.protocol)) return; } catch (e) { return; }

  const q = window.__qzVault = { version: 1 };
  const send = (t, data) => {
    try {
      window.location.href = 'pinea-bridge://vault?d=' + encodeURIComponent(JSON.stringify(Object.assign({ t }, data || {})));
    } catch (e) {}
  };
  const isInput = (el) => !!el && el.tagName === 'INPUT';
  const visible = (el) => {
    if (!el || el.disabled || el.readOnly) return false;
    try {
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) return false;
      const s = getComputedStyle(el);
      return s.visibility !== 'hidden' && s.display !== 'none';
    } catch (e) { return false; }
  };
  const visiblePasswords = () => Array.from(document.querySelectorAll('input[type="password"]')).filter(visible);
  const isNewPassword = (el) => ((el.getAttribute && el.getAttribute('autocomplete')) || '').toLowerCase().indexOf('new-password') !== -1;

  /* ---------- cross-document credential handoff ---------- */
  // 表单提交会立刻触发顶层导航，可能把同一任务的 pinea-bridge 导航顶掉导致
  // Rust 收不到 submit 时同步发出的 cred。因此提交瞬间把凭据暂存 sessionStorage
  // （同源、同标签，随标签关闭销毁），由同源新文档在加载后带走并立刻删除；
  // 跨域重定向读不到该键，等同于不生效。
  const CRED_KEY = '__pinea_vcred';
  let carried = null;
  try {
    const raw = sessionStorage.getItem(CRED_KEY);
    if (raw) {
      sessionStorage.removeItem(CRED_KEY);
      const c = JSON.parse(raw);
      if (c && typeof c.p === 'string' && c.p && c.p.length <= 1024 && typeof c.at === 'number' && Date.now() - c.at >= 0 && Date.now() - c.at <= 30000) {
        carried = { u: typeof c.u === 'string' ? c.u.slice(0, 320) : '', p: c.p };
      }
    }
  } catch (e) {}
  let armedAt = 0;
  function stashCred() {
    try {
      const all = visiblePasswords();
      const pws = all.filter((p) => !isNewPassword(p) || all.length === 1);
      const pw = pws.find((p) => (p.value || '').length > 0);
      if (!pw) return;
      const value = pw.value || '';
      if (!value || value.length > 1024) return;
      const uf = findUserField(pw);
      const username = uf ? (uf.value || '') : '';
      if (username.length > 320) return;
      armedAt = Date.now();
      sessionStorage.setItem(CRED_KEY, JSON.stringify({ u: username, p: value, at: armedAt }));
    } catch (e) {}
  }
  window.addEventListener('pagehide', () => {
    // 没有提交动作的离页（点链接等）：清掉可能残留的暂存。
    if (!armedAt) { try { sessionStorage.removeItem(CRED_KEY); } catch (e) {} }
  }, true);

  function findUserField(pw) {
    const scope = (pw.form || pw.closest('form') || document);
    const inputs = Array.from(scope.querySelectorAll('input'));
    const idx = inputs.indexOf(pw);
    const ok = (el) => {
      if (!visible(el)) return false;
      const t = (el.getAttribute('type') || 'text').toLowerCase();
      const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
      if (ac.indexOf('one-time-code') !== -1) return false;
      return t === 'text' || t === 'email' || t === 'tel' || t === '' || ac === 'username' || ac === 'email';
    };
    for (let i = idx - 1; i >= 0; i--) {
      if (ok(inputs[i])) return inputs[i];
    }
    for (let i = 0; i < inputs.length; i++) {
      if (inputs[i] !== pw && ok(inputs[i])) return inputs[i];
    }
    return null;
  }

  function findOtpField(scope) {
    const root = scope || document;
    const cands = Array.from(root.querySelectorAll('input'));
    for (const el of cands) {
      if (!visible(el)) continue;
      const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
      const nm = ((el.getAttribute('name') || '') + ' ' + (el.getAttribute('id') || '') + ' ' + (el.getAttribute('placeholder') || '')).toLowerCase();
      const type = (el.getAttribute('type') || 'text').toLowerCase();
      if (type === 'password' || type === 'email') continue;
      if (ac === 'one-time-code' || /otp|one[-_ ]?time|验证码|两步|2fa|totp|auth ?code/.test(nm)) return el;
    }
    return null;
  }

  function setValue(el, value) {
    try {
      const proto = Object.getPrototypeOf(el);
      const desc = Object.getOwnPropertyDescriptor(proto, 'value') || Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
      if (desc && desc.set) desc.set.call(el, value);
      else el.value = value;
    } catch (e) { try { el.value = value; } catch (e2) {} }
    try { el.dispatchEvent(new Event('input', { bubbles: true })); } catch (e) {}
    try { el.dispatchEvent(new Event('change', { bubbles: true })); } catch (e) {}
  }

  function fillField(field, entry) {
    const form = (field && (field.form || field.closest('form'))) || document;
    let pw = null;
    let user = null;
    if (field && isInput(field) && (field.type || '').toLowerCase() === 'password') {
      pw = field;
      user = findUserField(pw);
    } else if (field && isInput(field)) {
      user = field;
      pw = Array.from(form.querySelectorAll('input[type="password"]')).find(visible) || null;
    } else {
      pw = visiblePasswords().find((p) => !isNewPassword(p)) || visiblePasswords()[0] || null;
      user = pw ? findUserField(pw) : Array.from(form.querySelectorAll('input')).find((el) => {
        const t = (el.getAttribute('type') || 'text').toLowerCase();
        return (t === 'email' || t === 'text') && visible(el);
      });
    }
    if (!pw && !user) return false;
    if (user) setValue(user, entry.username || '');
    if (pw) {
      setValue(pw, entry.password || '');
      if (entry.otp) {
        const otp = findOtpField(form);
        if (otp && otp !== pw) setValue(otp, entry.otp);
      }
    }
    return true;
  }

  /* ---------- dropdown ---------- */
  let menuHost = null;
  let pending = null; // { id, field }
  let seq = 0;
  let lastQueryAt = 0;

  function hideMenu() {
    if (menuHost && menuHost.parentNode) menuHost.parentNode.removeChild(menuHost);
    menuHost = null;
  }

  function showMenu(field, items) {
    hideMenu();
    if (!items || !items.length) return;
    let rect;
    try { rect = field.getBoundingClientRect(); } catch (e) { return; }
    const host = document.createElement('div');
    host.setAttribute('data-pinea-vault', '1');
    host.style.cssText = 'all:initial;position:fixed;z-index:2147483647;';
    const root = host.attachShadow ? host.attachShadow({ mode: 'closed' }) : host;
    const wrap = document.createElement('div');
    wrap.style.cssText = 'font:13px/1.4 -apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;color:#1f2a24;background:#fff;border:1px solid #d6ddd8;border-radius:10px;box-shadow:0 8px 28px rgba(15,30,22,.18),0 1px 3px rgba(15,30,22,.12);overflow:hidden;min-width:220px;max-width:360px;padding:4px;box-sizing:border-box;';
    for (const it of items) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.style.cssText = 'display:flex;width:100%;align-items:center;gap:8px;padding:8px 9px;border:0;border-radius:7px;background:transparent;color:inherit;font:inherit;text-align:left;cursor:pointer;';
      const badge = document.createElement('span');
      badge.style.cssText = 'flex:none;width:22px;height:22px;border-radius:6px;background:#e7f1ea;color:#2f6b4f;display:inline-flex;align-items:center;justify-content:center;font-weight:700;font-size:12px;';
      badge.textContent = '🔑';
      const text = document.createElement('span');
      text.style.cssText = 'flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;';
      if (it.action === 'unlock') {
        text.textContent = '解锁保险库并填充密码';
      } else {
        text.textContent = (it.username || '（无用户名）') + ' · ' + (it.domain || '');
      }
      btn.appendChild(badge);
      btn.appendChild(text);
      btn.addEventListener('mouseenter', () => { btn.style.background = '#eef5f0'; });
      btn.addEventListener('mouseleave', () => { btn.style.background = 'transparent'; });
      btn.addEventListener('mousedown', (e) => { e.preventDefault(); });
      btn.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (it.action === 'unlock') {
          const id = 'u' + (++seq);
          pending = { id, field };
          hideMenu();
          send('unlock', { id });
          return;
        }
        if (fillField(field, it)) {
          send('used', { eid: it.id });
        }
        hideMenu();
      });
      wrap.appendChild(btn);
    }
    root.appendChild(wrap);
    (document.documentElement || document.body).appendChild(host);
    menuHost = host;
    const vw = window.innerWidth || document.documentElement.clientWidth || 0;
    const vh = window.innerHeight || document.documentElement.clientHeight || 0;
    const w = Math.min(Math.max(rect.width, 240), 360);
    let left = rect.left;
    if (left + w + 8 > vw) left = Math.max(8, vw - w - 8);
    host.style.left = Math.max(4, left) + 'px';
    try {
      const h = wrap.offsetHeight || 44 * items.length + 8;
      let top = rect.bottom + 6;
      if (top + h > vh - 8) top = Math.max(8, rect.top - h - 6);
      host.style.top = top + 'px';
    } catch (e) {}
  }

  function maybeQuery(field) {
    const now = Date.now();
    if (now - lastQueryAt < 1200) return;
    lastQueryAt = now;
    const id = 'q' + (++seq);
    pending = { id, field };
    send('q', { id });
  }

  q.receive = (id, data) => {
    if (!pending || pending.id !== id) return;
    const field = pending.field;
    pending = null;
    if (!data) return;
    if (data.closed) { hideMenu(); return; }
    if (data.locked) {
      if (document.contains(field)) showMenu(field, [{ action: 'unlock' }]);
      return;
    }
    if (!data.entries || !data.entries.length) { hideMenu(); return; }
    if (document.contains(field)) showMenu(field, data.entries);
  };

  /* ---------- focus / query ---------- */
  document.addEventListener('focusin', (e) => {
    if (!e.isTrusted) return;
    const t = e.target;
    if (!isInput(t)) return;
    const type = (t.getAttribute('type') || 'text').toLowerCase();
    if (type === 'password') {
      if (!isNewPassword(t)) maybeQuery(t);
      return;
    }
    if (type === 'text' || type === 'email' || type === 'tel') {
      const scope = t.form || document;
      const pw = Array.from(scope.querySelectorAll('input[type="password"]')).find((p) => visible(p) && !isNewPassword(p));
      if (pw) maybeQuery(t);
    }
  }, true);

  document.addEventListener('focusout', (e) => {
    if (!menuHost) return;
    // 延迟收起，允许点击菜单项（菜单点击在 mousedown 阻止了默认失焦）
    setTimeout(() => { hideMenu(); }, 180);
  }, true);
  document.addEventListener('scroll', () => hideMenu(), true);
  window.addEventListener('resize', () => hideMenu());

  /* ---------- credential capture ---------- */
  let credTimer = 0;
  let lastCred = { u: '', p: '', at: 0 };

  function sendCred() {
    const pws = visiblePasswords().filter((p) => !isNewPassword(p) || visiblePasswords().length === 1);
    const pw = pws.find((p) => (p.value || '').length > 0);
    if (!pw) return;
    const value = pw.value || '';
    if (!value || value.length > 1024) return;
    const uf = findUserField(pw);
    const username = uf ? (uf.value || '') : '';
    if (username.length > 320) return;
    const now = Date.now();
    if (lastCred.u === username && lastCred.p === value && now - lastCred.at < 60000) return;
    lastCred = { u: username, p: value, at: now };
    send('cred', { u: username, p: value });
  }

  function scheduleCred(delay) {
    clearTimeout(credTimer);
    credTimer = setTimeout(sendCred, delay == null ? 450 : delay);
  }

  document.addEventListener('input', (e) => {
    const t = e.target;
    if (!isInput(t)) return;
    const type = (t.getAttribute('type') || 'text').toLowerCase();
    if (type === 'password') {
      if (!isNewPassword(t)) scheduleCred(450);
      return;
    }
    if (type === 'text' || type === 'email' || type === 'tel') {
      const scope = t.form || document;
      if (scope.querySelector('input[type="password"]')) scheduleCred(250);
    }
  }, true);

  document.addEventListener('change', (e) => {
    const t = e.target;
    if (!isInput(t)) return;
    const type = (t.getAttribute('type') || 'text').toLowerCase();
    if (type === 'password' && !isNewPassword(t)) sendCred();
  }, true);

  /* ---------- login success watcher (SPA / no reload) ---------- */
  let watchTimer = 0;
  function watchLoginSuccess() {
    if (watchTimer) return;
    const startHref = location.href;
    const start = Date.now();
    const tick = () => {
      const hasPw = visiblePasswords().length > 0;
      const hrefChanged = location.href !== startHref;
      const elapsed = Date.now() - start;
      if ((!hasPw && elapsed > 450) || (hrefChanged && elapsed > 500)) {
        send('login-ok', {});
        watchTimer = 0;
        return;
      }
      if (elapsed > 12000) { watchTimer = 0; return; }
      watchTimer = setTimeout(tick, 400);
    };
    watchTimer = setTimeout(tick, 450);
  }

  document.addEventListener('submit', () => {
    if (visiblePasswords().length > 0) {
      sendCred();
      stashCred();
      watchLoginSuccess();
    }
  }, true);

  const isSubmitBtn = (btn) => {
    if (!btn) return false;
    const tag = btn.tagName;
    if (tag === 'INPUT') return /^(submit|image)$/i.test(btn.type || '');
    if (tag === 'BUTTON') return (btn.getAttribute('type') || 'submit').toLowerCase() === 'submit';
    return false;
  };

  document.addEventListener('click', (e) => {
    if (visiblePasswords().length === 0) return;
    const t = e.target;
    const btn = t && t.closest && t.closest('button,input[type="submit"],input[type="button"],[role="button"]');
    if (btn) {
      if (isSubmitBtn(btn)) stashCred();
      setTimeout(sendCred, 120);
      setTimeout(watchLoginSuccess, 180);
    }
  }, true);

  document.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && visiblePasswords().length > 0) {
      stashCred();
      setTimeout(sendCred, 120);
      setTimeout(watchLoginSuccess, 180);
    }
  }, true);

  /* ---------- hooks called from Rust ---------- */
  if (carried) {
    let sentCarried = false;
    const fire = () => {
      if (sentCarried) return;
      sentCarried = true;
      setTimeout(() => {
        try {
          send('landed', { u: carried.u, p: carried.p, hp: visiblePasswords().length > 0 });
        } catch (e) {}
      }, 260);
    };
    if (document.readyState === 'complete') fire();
    else window.addEventListener('load', fire, { once: true });
    setTimeout(fire, 3000);
  }

  q.reportAfterLoad = () => {
    setTimeout(() => { send('loaded', { hp: visiblePasswords().length > 0 }); }, 260);
  };

  q.hasVisiblePassword = () => visiblePasswords().length > 0;

  q.fillNow = (entries) => {
    if (!entries || !entries.length) return false;
    const ok = fillField(null, entries[0]);
    if (ok) send('used', { eid: entries[0].id });
    return ok;
  };
})();
"##;
