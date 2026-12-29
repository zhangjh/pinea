//! 通用密钥存取（AI API Key 等敏感字符串）。
//!
//! 约定：明文不写入 SQLite、不进入同步事件、不打印到日志。
//! - macOS：登录钥匙串通用密码条目（service 按 debug/release 区分，与
//!   vault/platform.rs 一致：调试二进制是 ad-hoc 签名，条目 ACL 身份不同）。
//! - Windows：DPAPI（CurrentUser）加密，密文 base64 存 `settings` 表
//!   `secret.<name>`；密文绑定本机当前用户，拷走数据库也解不开。
//! - 其他平台（Linux 等）：无系统钥匙串 API，写入/读取返回明确错误，
//!   由调用方在界面提示；不会降级为明文落盘。

use rusqlite::Connection;

pub fn backend() -> &'static str {
    imp::backend()
}

pub fn set_secret(db: &Connection, name: &str, value: &str) -> Result<(), String> {
    imp::set_secret(db, name, value)
}

/// `Ok(None)` 表示尚未设置；`Err` 表示平台钥匙串/解密失败。
pub fn get_secret(db: &Connection, name: &str) -> Result<Option<String>, String> {
    imp::get_secret(db, name)
}

pub fn delete_secret(db: &Connection, name: &str) -> Result<(), String> {
    imp::delete_secret(db, name)
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password_options,
        PasswordOptions,
    };

    #[cfg(debug_assertions)]
    const SERVICE: &str = "cn.zhangjh.pinea.secrets.debug";
    #[cfg(not(debug_assertions))]
    const SERVICE: &str = "cn.zhangjh.pinea.secrets";
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

    pub fn backend() -> &'static str {
        "keychain"
    }

    /// 调试端到端脚本在隔离 HOME 下运行，此时登录钥匙串不可用（SecItemAdd
    /// 会挂起等待系统解锁对话框）；与 vault/platform.rs 相同的跳过策略。
    fn skip_for_e2e() -> bool {
        cfg!(debug_assertions) && std::env::var_os("PINEA_E2E").is_some()
    }

    pub fn set_secret(_db: &Connection, name: &str, value: &str) -> Result<(), String> {
        if skip_for_e2e() {
            return Err("E2E 隔离环境跳过系统钥匙串".into());
        }
        let _ = delete_generic_password(SERVICE, name);
        let mut opts = PasswordOptions::new_generic_password(SERVICE, name);
        opts.set_label("松针 AI 密钥");
        opts.set_description("松针 AI 通道的 API Key（受登录钥匙串保护）");
        set_generic_password_options(value.as_bytes(), opts)
            .map_err(|e| format!("写入系统钥匙串失败: {e}"))?;
        Ok(())
    }

    pub fn get_secret(_db: &Connection, name: &str) -> Result<Option<String>, String> {
        if skip_for_e2e() {
            return Err("E2E 隔离环境跳过系统钥匙串".into());
        }
        match get_generic_password(SERVICE, name) {
            Ok(raw) => Ok(Some(String::from_utf8_lossy(&raw).into_owned())),
            Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(e) => Err(format!("读取系统钥匙串失败: {e}")),
        }
    }

    pub fn delete_secret(_db: &Connection, name: &str) -> Result<(), String> {
        if skip_for_e2e() {
            return Ok(());
        }
        let _ = delete_generic_password(SERVICE, name);
        Ok(())
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::db::{get_setting, set_setting};
    use crate::vault::platform::{dpapi_protect, dpapi_unprotect};
    use base64::Engine as _;

    pub fn backend() -> &'static str {
        "dpapi"
    }

    fn storage_key(name: &str) -> String {
        format!("secret.{name}")
    }

    pub fn set_secret(db: &Connection, name: &str, value: &str) -> Result<(), String> {
        let enc = dpapi_protect(value.as_bytes())?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(enc);
        set_setting(db, &storage_key(name), &b64)
    }

    pub fn get_secret(db: &Connection, name: &str) -> Result<Option<String>, String> {
        let Some(b64) = get_setting(db, &storage_key(name)) else {
            return Ok(None);
        };
        let enc = base64::engine::general_purpose::STANDARD
            .decode(b64.trim())
            .map_err(|e| format!("密钥密文损坏: {e}"))?;
        let raw = dpapi_unprotect(&enc)?;
        Ok(Some(String::from_utf8_lossy(&raw).into_owned()))
    }

    pub fn delete_secret(db: &Connection, name: &str) -> Result<(), String> {
        db.execute(
            "DELETE FROM settings WHERE key = ?1",
            rusqlite::params![storage_key(name)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::*;

    pub fn backend() -> &'static str {
        ""
    }

    pub fn set_secret(_db: &Connection, _name: &str, _value: &str) -> Result<(), String> {
        Err("当前平台不支持系统钥匙串，无法保存 API Key".into())
    }

    pub fn get_secret(_db: &Connection, _name: &str) -> Result<Option<String>, String> {
        Err("当前平台不支持系统钥匙串，无法读取 API Key".into())
    }

    pub fn delete_secret(_db: &Connection, _name: &str) -> Result<(), String> {
        Ok(())
    }
}
