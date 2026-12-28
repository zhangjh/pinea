//! 内置密码保险库（design.md §7.4）。
//!
//! 存储分成两层：
//! - `vault.db`（独立于 `pinea.db`）：`meta` 存 KDF 参数与三种包裹后的 DEK，
//!   `entries` 存条目密文（XChaCha20-Poly1305，条目级 nonce + AAD 绑定 id/域名）。
//! - 系统密钥层：macOS 登录钥匙串条目 + LocalAuthentication 用户在场验证，或 Windows
//!   DPAPI（+ Windows Hello）。系统层只保管「本地解锁密钥」LK，DEK 由 LK 加密后
//!   落在 `vault.db`，任何情况下 DEK 都不以明文落盘。
//!
//! 条目元数据（站点域名、用户名、标题）明文存放，用于列表与同源匹配；密码、
//! TOTP 密钥、备注在密文负载里。解锁后的 DEK 只驻内存（`Zeroizing`），
//! 闲置/锁屏/休眠/退出时清零。

pub mod autofill;
pub mod crypto;
pub mod import;
pub mod platform;

use crate::db::{new_id, now_ms};
use crate::shell::Shell;
use base64::Engine as _;
use crypto::{
    derive_key, generate_password, generate_recovery_code, open, seal, totp_now, GenOptions,
    KdfParams, KEY_LEN, SALT_LEN,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use zeroize::Zeroizing;

const META_MASTER_SALT: &str = "master_salt";
const META_MASTER_PARAMS: &str = "master_params";
const META_MASTER_WRAP: &str = "master_wrap";
const META_RECOVERY_SALT: &str = "recovery_salt";
const META_RECOVERY_WRAP: &str = "recovery_wrap";
const META_OS_WRAP: &str = "os_wrap";
const META_OS_TOKEN: &str = "os_token";
const META_OS_BACKEND: &str = "os_backend";
const META_AUTO_LOCK: &str = "auto_lock_minutes";
const META_CREATED_AT: &str = "created_at";

const AAD_MASTER: &[u8] = b"pinea-vault:master:v1";
const AAD_RECOVERY: &[u8] = b"pinea-vault:recovery:v1";
const AAD_OS: &[u8] = b"pinea-vault:os:v1";

pub const DEFAULT_AUTO_LOCK_MIN: u32 = 15;
const MIN_PASSWORD_LEN: usize = 8;

fn b64(v: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v)
}

fn b64d(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|e| format!("密文格式错误: {e}"))
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct VaultStatus {
    /// 保险库数据库可用（应用数据目录可读写）
    pub available: bool,
    pub initialized: bool,
    pub unlocked: bool,
    /// 已绑定本机钥匙串 / DPAPI 免密解锁
    pub os_unlock: bool,
    /// "keychain" | "dpapi" | ""
    pub os_backend: String,
    pub has_recovery: bool,
    pub auto_lock_minutes: u32,
    pub entry_count: usize,
    pub platform_os: String,
    /// 距下次尝试解锁的等待秒数（连续输错后的退避）
    pub retry_after_secs: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct OtpNow {
    pub code: String,
    pub remaining: u64,
    pub period: u64,
}

#[derive(Serialize, Clone, Debug, Default, Deserialize)]
pub struct EntryDraft {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub totp: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct EntryView {
    pub id: String,
    pub domain: String,
    pub url: String,
    pub title: String,
    pub username: String,
    pub password: String,
    pub totp: String,
    pub notes: String,
    pub has_totp: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: i64,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
struct EntryPayload {
    #[serde(default)]
    password: String,
    #[serde(default)]
    totp: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
}

/// 页面自动填充用的条目视图（只在下发时按当前标签域名过滤）。
#[derive(Serialize, Clone, Debug)]
pub struct AutofillEntry {
    pub id: String,
    pub username: String,
    pub password: String,
    pub domain: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub otp: Option<String>,
}

/// 页面输入的登录凭据候选（仅在内存中短暂保留，用于保存提示）。
#[derive(Clone, Debug)]
pub struct CredCandidate {
    pub origin: String,
    pub host: String,
    pub username: String,
    pub password: Zeroizing<String>,
    pub at: i64,
}

/// 待用户确认的保存/更新密码请求。
#[derive(Clone, Debug)]
pub struct PendingSave {
    pub tab_id: String,
    pub origin: String,
    pub host: String,
    pub username: String,
    pub password: Zeroizing<String>,
    pub at: i64,
    /// 最后一次展示提示时所在的文档主机（登录页跨域跳转后与新文档不同，
    /// 保存/关闭回调按它校验，避免提示随旧文档一起消失后无法操作）。
    pub prompt_host: String,
}

pub struct Vault {
    path: Option<PathBuf>,
    conn: Option<Connection>,
    dek: Option<Zeroizing<[u8; KEY_LEN]>>,
    pub candidates: HashMap<String, CredCandidate>,
    pub pending_saves: HashMap<String, PendingSave>,
    failed_attempts: u32,
    blocked_until: i64,
    last_tick_at: i64,
}

impl Vault {
    /// `path = None` 时不落盘（单测里 Core 默认值）；生产环境由 `shell::run`
    /// 设为应用数据目录下的 `vault.db`。
    pub fn new(path: Option<PathBuf>) -> Self {
        Vault {
            path,
            conn: None,
            dek: None,
            candidates: HashMap::new(),
            pending_saves: HashMap::new(),
            failed_attempts: 0,
            blocked_until: 0,
            last_tick_at: now_ms(),
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.dek.is_some()
    }

    fn ensure_conn(&mut self) -> Result<(), String> {
        if self.conn.is_some() {
            return Ok(());
        }
        let path = self
            .path
            .clone()
            .ok_or_else(|| "保险库存储不可用".to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("无法创建保险库目录: {e}"))?;
        }
        let conn = Connection::open(&path).map_err(|e| format!("无法打开保险库数据库: {e}"))?;
        // 保险库数据卷单独收紧权限（Unix）。
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS entries (
                id TEXT PRIMARY KEY,
                domain TEXT NOT NULL,
                url TEXT NOT NULL DEFAULT '',
                title TEXT NOT NULL DEFAULT '',
                username TEXT NOT NULL DEFAULT '',
                has_totp INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                last_used_at INTEGER NOT NULL DEFAULT 0,
                blob BLOB NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_entries_domain ON entries(domain);",
        )
        .map_err(|e| format!("初始化保险库失败: {e}"))?;
        self.conn = Some(conn);
        Ok(())
    }

    fn get_meta(&self, key: &str) -> Option<String> {
        self.conn.as_ref()?.query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    fn set_meta(&self, key: &str, value: &str) {
        if let Some(conn) = self.conn.as_ref() {
            let _ = conn.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            );
        }
    }

    fn del_meta(&self, key: &str) {
        if let Some(conn) = self.conn.as_ref() {
            let _ = conn.execute("DELETE FROM meta WHERE key = ?1", params![key]);
        }
    }

    pub fn auto_lock_minutes(&self) -> u32 {
        self.get_meta(META_AUTO_LOCK)
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(DEFAULT_AUTO_LOCK_MIN)
    }

    pub fn status(&mut self) -> VaultStatus {
        let mut out = VaultStatus {
            platform_os: platform::os_backend().to_string(),
            auto_lock_minutes: DEFAULT_AUTO_LOCK_MIN,
            ..Default::default()
        };
        if self.path.is_none() {
            return out;
        }
        if self.ensure_conn().is_err() {
            return out;
        }
        let initialized = self.get_meta(META_MASTER_WRAP).is_some();
        let entries: usize = self
            .conn
            .as_ref()
            .and_then(|c| c.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0)).ok())
            .unwrap_or(0) as usize;
        let now = now_ms();
        out.available = true;
        out.initialized = initialized;
        out.unlocked = self.dek.is_some();
        out.os_backend = self.get_meta(META_OS_BACKEND).unwrap_or_default();
        out.os_unlock = self.get_meta(META_OS_WRAP).is_some()
            && self.get_meta(META_OS_TOKEN).is_some()
            && out.os_backend == platform::os_backend();
        out.has_recovery = self.get_meta(META_RECOVERY_WRAP).is_some();
        out.auto_lock_minutes = self.auto_lock_minutes();
        out.entry_count = entries;
        out.retry_after_secs = if self.blocked_until > now {
            ((self.blocked_until - now) / 1000) as u64
        } else {
            0
        };
        out
    }

    fn parse_params(s: &str) -> KdfParams {
        let mut out = KdfParams::default();
        for part in s.split(',') {
            if let Some((k, v)) = part.split_once('=') {
                match k.trim() {
                    "m" => out.m_cost = v.trim().parse().unwrap_or(out.m_cost),
                    "t" => out.t_cost = v.trim().parse().unwrap_or(out.t_cost),
                    "p" => out.p_cost = v.trim().parse().unwrap_or(out.p_cost),
                    _ => {}
                }
            }
        }
        out
    }

    fn params_str(p: KdfParams) -> String {
        format!("m={},t={},p={}", p.m_cost, p.t_cost, p.p_cost)
    }

    fn note_failure(&mut self) {
        let now = now_ms();
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        if self.failed_attempts >= 5 {
            // 5 次起每次失败追加 30 秒冷却（封顶 5 分钟）
            let extra = ((self.failed_attempts - 4).min(10)) as i64 * 30_000;
            self.blocked_until = now + extra;
        }
    }

    fn check_backoff(&self) -> Result<(), String> {
        let now = now_ms();
        if self.blocked_until > now {
            let secs = ((self.blocked_until - now) + 999) / 1000;
            return Err(format!("尝试次数过多，请 {secs} 秒后再试"));
        }
        Ok(())
    }

    /// 首次创建保险库：生成 DEK、主密码包裹、恢复码包裹，并尽力绑定系统钥匙串。
    /// 返回一次性恢复码。
    pub fn setup(&mut self, password: &str) -> Result<String, String> {
        self.ensure_conn()?;
        if self.get_meta(META_MASTER_WRAP).is_some() {
            return Err("保险库已存在".into());
        }
        if password.chars().count() < MIN_PASSWORD_LEN {
            return Err(format!("主密码至少 {MIN_PASSWORD_LEN} 个字符"));
        }
        let params = KdfParams::default();
        let dek = crypto::random_key();
        let salt = crypto::random_bytes(SALT_LEN);
        let kek = derive_key(password.as_bytes(), &salt, params)?;
        let wrap = seal(kek.as_ref(), AAD_MASTER, dek.as_ref());
        let rec_code = generate_recovery_code();
        let rec_salt = crypto::random_bytes(SALT_LEN);
        let rec_kek = crypto::recovery_key(&rec_code, &rec_salt, params)?;
        let rec_wrap = seal(rec_kek.as_ref(), AAD_RECOVERY, dek.as_ref());
        let now = now_ms();
        self.set_meta(META_CREATED_AT, &now.to_string());
        self.set_meta(META_MASTER_SALT, &b64(&salt));
        self.set_meta(META_MASTER_PARAMS, &Self::params_str(params));
        self.set_meta(META_MASTER_WRAP, &b64(&wrap));
        self.set_meta(META_RECOVERY_SALT, &b64(&rec_salt));
        self.set_meta(META_RECOVERY_WRAP, &b64(&rec_wrap));
        self.set_meta(META_AUTO_LOCK, &DEFAULT_AUTO_LOCK_MIN.to_string());
        self.dek = Some(dek);
        self.failed_attempts = 0;
        self.blocked_until = 0;
        // 系统钥匙串 / DPAPI 绑定失败不阻塞创建（界面可稍后重试）。
        // 单测环境不触碰真实钥匙串，避免污染本机登录钥匙串。
        #[cfg(not(test))]
        {
            let _ = self.os_enable_locked();
        }
        Ok(rec_code)
    }

    pub fn unlock_with_password(&mut self, password: &str) -> Result<(), String> {
        self.ensure_conn()?;
        self.check_backoff()?;
        let salt = b64d(&self.get_meta(META_MASTER_SALT).ok_or("保险库尚未初始化")?)?;
        let params = Self::parse_params(&self.get_meta(META_MASTER_PARAMS).unwrap_or_default());
        let wrap = b64d(&self.get_meta(META_MASTER_WRAP).ok_or("保险库尚未初始化")?)?;
        let kek = derive_key(password.as_bytes(), &salt, params)?;
        let dek = open(kek.as_ref(), AAD_MASTER, &wrap)
            .map_err(|_| {
                self.note_failure();
                "主密码不正确".to_string()
            })?;
        if dek.len() != KEY_LEN {
            return Err("保险库密钥损坏".into());
        }
        let mut k = Zeroizing::new([0u8; KEY_LEN]);
        k.copy_from_slice(&dek);
        self.dek = Some(k);
        self.failed_attempts = 0;
        self.blocked_until = 0;
        self.last_tick_at = now_ms();
        Ok(())
    }

    pub fn unlock_with_recovery(&mut self, code: &str) -> Result<(), String> {
        self.ensure_conn()?;
        self.check_backoff()?;
        let salt = b64d(&self.get_meta(META_RECOVERY_SALT).ok_or("保险库未生成恢复码")?)?;
        let wrap = b64d(&self.get_meta(META_RECOVERY_WRAP).ok_or("保险库未生成恢复码")?)?;
        let params = Self::parse_params(&self.get_meta(META_MASTER_PARAMS).unwrap_or_default());
        let kek = crypto::recovery_key(code, &salt, params)?;
        let dek = open(kek.as_ref(), AAD_RECOVERY, &wrap)
            .map_err(|_| {
                self.note_failure();
                "恢复码不正确".to_string()
            })?;
        if dek.len() != KEY_LEN {
            return Err("保险库密钥损坏".into());
        }
        let mut k = Zeroizing::new([0u8; KEY_LEN]);
        k.copy_from_slice(&dek);
        self.dek = Some(k);
        self.failed_attempts = 0;
        self.blocked_until = 0;
        self.last_tick_at = now_ms();
        Ok(())
    }

    /// 设置/确认解锁后的 DEK（由外部在系统钥匙串验证通过后调用）。
    pub fn adopt_dek(&mut self, dek: Zeroizing<[u8; KEY_LEN]>) {
        self.dek = Some(dek);
        self.failed_attempts = 0;
        self.blocked_until = 0;
        self.last_tick_at = now_ms();
    }

    pub fn lock(&mut self) {
        self.dek = None;
        self.candidates.clear();
        self.pending_saves.clear();
    }

    /// 用当前内存中的 DEK 把系统钥匙串绑定补上（或重新绑定）。
    pub fn os_enable(&mut self) -> Result<(), String> {
        self.ensure_conn()?;
        self.os_enable_locked()
    }

    fn os_enable_locked(&mut self) -> Result<(), String> {
        let backend = platform::os_backend();
        if backend.is_empty() {
            return Err("当前平台不支持系统钥匙串免密解锁".into());
        }
        let dek = self
            .dek
            .as_ref()
            .ok_or_else(|| "保险库已锁定".to_string())?;
        let lk = crypto::random_key();
        let token = platform::store_local_key(lk.as_ref())?;
        let wrapped = seal(lk.as_ref(), AAD_OS, dek.as_ref());
        self.set_meta(META_OS_BACKEND, backend);
        self.set_meta(META_OS_TOKEN, &b64(&token));
        self.set_meta(META_OS_WRAP, &b64(&wrapped));
        Ok(())
    }

    pub fn os_disable(&mut self) {
        platform::delete_local_key();
        self.del_meta(META_OS_WRAP);
        self.del_meta(META_OS_TOKEN);
        self.del_meta(META_OS_BACKEND);
    }

    /// 读取系统解锁所需材料（不触碰系统钥匙串，避免持锁弹系统验证框）。
    pub fn os_unlock_material(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        let backend = self.get_meta(META_OS_BACKEND).unwrap_or_default();
        if backend.is_empty() || backend != platform::os_backend() {
            return Err("未绑定本机系统钥匙串解锁".into());
        }
        let token = b64d(&self.get_meta(META_OS_TOKEN).ok_or("系统解锁材料缺失")?)?;
        let wrap = b64d(&self.get_meta(META_OS_WRAP).ok_or("系统解锁材料缺失")?)?;
        Ok((token, wrap))
    }

    /// 用系统钥匙串返回的 LK 解开 DEK，写入内存。
    pub fn complete_os_unlock(&mut self, lk: &[u8], wrap: &[u8]) -> Result<(), String> {
        let dek = open(lk, AAD_OS, wrap)?;
        if dek.len() != KEY_LEN {
            return Err("保险库密钥损坏".into());
        }
        let mut k = Zeroizing::new([0u8; KEY_LEN]);
        k.copy_from_slice(&dek);
        self.adopt_dek(k);
        Ok(())
    }

    pub fn set_auto_lock_minutes(&mut self, minutes: u32) {
        let allowed = [0u32, 5, 15, 30, 60];
        let v = if allowed.contains(&minutes) {
            minutes
        } else {
            DEFAULT_AUTO_LOCK_MIN
        };
        self.set_meta(META_AUTO_LOCK, &v.to_string());
    }

    /// 校验旧主密码后重包裹 DEK（不重加密条目，恢复码继续有效）。
    pub fn change_master_password(&mut self, old: &str, new: &str) -> Result<(), String> {
        self.ensure_conn()?;
        if new.chars().count() < MIN_PASSWORD_LEN {
            return Err(format!("新主密码至少 {MIN_PASSWORD_LEN} 个字符"));
        }
        let salt = b64d(&self.get_meta(META_MASTER_SALT).ok_or("保险库尚未初始化")?)?;
        let params = Self::parse_params(&self.get_meta(META_MASTER_PARAMS).unwrap_or_default());
        let wrap = b64d(&self.get_meta(META_MASTER_WRAP).ok_or("保险库尚未初始化")?)?;
        let kek = derive_key(old.as_bytes(), &salt, params)?;
        let dek = open(kek.as_ref(), AAD_MASTER, &wrap).map_err(|_| "当前主密码不正确".to_string())?;
        if dek.len() != KEY_LEN {
            return Err("保险库密钥损坏".into());
        }
        let new_salt = crypto::random_bytes(SALT_LEN);
        let new_kek = derive_key(new.as_bytes(), &new_salt, params)?;
        let new_wrap = seal(new_kek.as_ref(), AAD_MASTER, &dek);
        self.set_meta(META_MASTER_SALT, &b64(&new_salt));
        self.set_meta(META_MASTER_WRAP, &b64(&new_wrap));
        Ok(())
    }

    /// 重新生成恢复码（旧恢复码立即失效），要求已解锁。
    pub fn regenerate_recovery(&mut self) -> Result<String, String> {
        self.ensure_conn()?;
        let dek = self
            .dek
            .as_ref()
            .ok_or_else(|| "保险库已锁定".to_string())?
            .clone();
        let params = Self::parse_params(&self.get_meta(META_MASTER_PARAMS).unwrap_or_default());
        let code = generate_recovery_code();
        let salt = crypto::random_bytes(SALT_LEN);
        let kek = crypto::recovery_key(&code, &salt, params)?;
        let wrap = seal(kek.as_ref(), AAD_RECOVERY, dek.as_ref());
        self.set_meta(META_RECOVERY_SALT, &b64(&salt));
        self.set_meta(META_RECOVERY_WRAP, &b64(&wrap));
        Ok(code)
    }

    // ------------------------------------------------------------------
    // 条目
    // ------------------------------------------------------------------

    fn require_dek(&self) -> Result<&Zeroizing<[u8; KEY_LEN]>, String> {
        self.dek.as_ref().ok_or_else(|| "保险库已锁定".to_string())
    }

    fn entry_aad(id: &str, domain: &str) -> Vec<u8> {
        format!("pinea-vault:entry:v1:{id}:{domain}").into_bytes()
    }

    fn decrypt_entry(
        &self,
        id: &str,
        domain: &str,
        url: &str,
        title: &str,
        username: &str,
        has_totp: bool,
        created_at: i64,
        updated_at: i64,
        last_used_at: i64,
        blob: &[u8],
    ) -> Result<EntryView, String> {
        let dek = self.require_dek()?;
        let aad = Self::entry_aad(id, domain);
        let plain = open(dek.as_ref(), &aad, blob)?;
        let payload: EntryPayload =
            serde_json::from_slice(&plain).map_err(|e| format!("条目内容损坏: {e}"))?;
        Ok(EntryView {
            id: id.to_string(),
            domain: domain.to_string(),
            url: if payload.url.is_empty() {
                url.to_string()
            } else {
                payload.url
            },
            title: if payload.title.is_empty() {
                title.to_string()
            } else {
                payload.title
            },
            username: username.to_string(),
            password: payload.password,
            totp: payload.totp,
            notes: payload.notes,
            has_totp,
            created_at,
            updated_at,
            last_used_at,
        })
    }

    /// 同步用：导出全部条目的密文行（不解密，blob 原样）。
    /// 返回 (id, domain, url, title, username, has_totp, created_at, updated_at, blob_b64)。
    pub fn export_raw_entries(
        &mut self,
    ) -> Result<Vec<(String, String, String, String, String, bool, i64, i64, String)>, String> {
        self.ensure_conn()?;
        let conn = self.conn.as_ref().unwrap();
        let mut stmt = conn
            .prepare("SELECT id, domain, url, title, username, has_totp, created_at, updated_at, blob FROM entries")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)? != 0,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, Vec<u8>>(8)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (id, domain, url, title, username, has_totp, ca, ua, blob) =
                row.map_err(|e| e.to_string())?;
            out.push((id, domain, url, title, username, has_totp, ca, ua, b64(&blob)));
        }
        Ok(out)
    }

    /// 同步用：写入一条远端密文行（同 id 覆盖）。DEK 必须与本机一致
    /// （同步 meta 保证），否则解密时报错而不是静默损坏。
    #[allow(clippy::too_many_arguments)]
    pub fn apply_raw_entry(
        &mut self,
        id: &str,
        domain: &str,
        url: &str,
        title: &str,
        username: &str,
        has_totp: bool,
        created_at: i64,
        updated_at: i64,
        blob_b64: &str,
    ) -> Result<(), String> {
        self.ensure_conn()?;
        let blob = b64d(blob_b64)?;
        let conn = self.conn.as_ref().unwrap();
        conn.execute(
            "INSERT INTO entries (id, domain, url, title, username, has_totp, created_at, updated_at, last_used_at, blob)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,0,?9)
             ON CONFLICT(id) DO UPDATE SET domain=excluded.domain, url=excluded.url,
               title=excluded.title, username=excluded.username, has_totp=excluded.has_totp,
               updated_at=excluded.updated_at, blob=excluded.blob",
            params![id, domain, url, title, username, has_totp as i64, created_at, updated_at, blob],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_raw_entry(&mut self, id: &str) -> Result<(), String> {
        self.ensure_conn()?;
        let conn = self.conn.as_ref().unwrap();
        conn.execute("DELETE FROM entries WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 同步用：主密码/恢复码包裹 DEK 的 meta（新设备恢复保险库所需，
    /// 本身不含明文密钥）。未初始化返回 None。
    pub fn export_wraps(&mut self) -> Option<serde_json::Value> {
        if self.ensure_conn().is_err() {
            return None;
        }
        let master_wrap = self.get_meta(META_MASTER_WRAP)?;
        Some(serde_json::json!({
            "master_salt": self.get_meta(META_MASTER_SALT).unwrap_or_default(),
            "master_params": self.get_meta(META_MASTER_PARAMS).unwrap_or_default(),
            "master_wrap": master_wrap,
            "recovery_salt": self.get_meta(META_RECOVERY_SALT).unwrap_or_default(),
            "recovery_wrap": self.get_meta(META_RECOVERY_WRAP).unwrap_or_default(),
            "created_at": self.get_meta(META_CREATED_AT).unwrap_or_default(),
        }))
    }

    /// 同步用：新设备从同步数据装入包裹 meta（仅当本机未初始化时）。
    pub fn import_wraps(&mut self, v: &serde_json::Value) -> Result<bool, String> {
        self.ensure_conn()?;
        if self.get_meta(META_MASTER_WRAP).is_some() {
            return Ok(false);
        }
        let get = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        if get("master_wrap").is_empty() {
            return Ok(false);
        }
        self.set_meta(META_MASTER_SALT, &get("master_salt"));
        self.set_meta(META_MASTER_PARAMS, &get("master_params"));
        self.set_meta(META_MASTER_WRAP, &get("master_wrap"));
        self.set_meta(META_RECOVERY_SALT, &get("recovery_salt"));
        self.set_meta(META_RECOVERY_WRAP, &get("recovery_wrap"));
        self.set_meta(META_CREATED_AT, &get("created_at"));
        self.set_meta(META_AUTO_LOCK, &DEFAULT_AUTO_LOCK_MIN.to_string());
        Ok(true)
    }

    /// 校验主密码是否正确（不改变解锁状态之外的副作用：成功即解锁）。
    pub fn verify_master_password(&mut self, password: &str) -> Result<bool, String> {
        match self.unlock_with_password(password) {
            Ok(()) => Ok(true),
            Err(e) if e.contains("不正确") => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn is_initialized(&mut self) -> bool {
        self.ensure_conn().is_ok() && self.get_meta(META_MASTER_WRAP).is_some()
    }

    pub fn list_entries(&mut self) -> Result<Vec<EntryView>, String> {
        self.ensure_conn()?;
        self.require_dek()?;
        let conn = self.conn.as_ref().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, domain, url, title, username, has_totp, created_at, updated_at, last_used_at, blob
                 FROM entries ORDER BY domain COLLATE NOCASE ASC, username COLLATE NOCASE ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)? != 0,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, Vec<u8>>(9)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (id, domain, url, title, username, has_totp, ca, ua, la, blob) =
                row.map_err(|e| e.to_string())?;
            out.push(self.decrypt_entry(
                &id, &domain, &url, &title, &username, has_totp, ca, ua, la, &blob,
            )?);
        }
        Ok(out)
    }

    pub fn get_entry(&mut self, id: &str) -> Result<EntryView, String> {
        self.ensure_conn()?;
        self.require_dek()?;
        let conn = self.conn.as_ref().unwrap();
        let row = conn
            .query_row(
                "SELECT id, domain, url, title, username, has_totp, created_at, updated_at, last_used_at, blob
                 FROM entries WHERE id = ?1",
                params![id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i64>(5)? != 0,
                        r.get::<_, i64>(6)?,
                        r.get::<_, i64>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, Vec<u8>>(9)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "条目不存在".to_string())?;
        self.decrypt_entry(
            &row.0, &row.1, &row.2, &row.3, &row.4, row.5, row.6, row.7, row.8, &row.9,
        )
    }

    pub fn save_entry(&mut self, draft: &EntryDraft) -> Result<EntryView, String> {
        self.ensure_conn()?;
        let dek = self.require_dek()?.clone();
        let domain = normalize_site(&draft.domain)?;
        let username = draft.username.trim().to_string();
        let password = draft.password.clone();
        let totp = draft.totp.trim().to_string();
        if password.is_empty() && totp.is_empty() {
            return Err("密码不能为空".into());
        }
        if !totp.is_empty() {
            crypto::parse_otpauth(&totp).map_err(|e| format!("TOTP 密钥无效：{e}"))?;
        }
        let url = draft.url.trim().to_string();
        let title = draft.title.trim().to_string();
        let notes = draft.notes.clone();
        let now = now_ms();
        let payload = EntryPayload {
            password,
            totp: totp.clone(),
            notes,
            url: url.clone(),
            title: title.clone(),
        };
        let payload_json = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;

        let existing: Option<(String, i64)> = if let Some(ref id) = draft.id {
            let conn = self.conn.as_ref().unwrap();
            conn.query_row(
                "SELECT id, created_at FROM entries WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .map(|(i, c)| (i, c))
            .ok_or_else(|| "要编辑的条目不存在".to_string())?
            .into()
        } else {
            let conn = self.conn.as_ref().unwrap();
            conn.query_row(
                "SELECT id, created_at FROM entries WHERE domain = ?1 AND username = ?2 LIMIT 1",
                params![domain, username],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        };

        let (id, created_at) = match existing {
            Some((id, ca)) => {
                let aad = Self::entry_aad(&id, &domain);
                let blob = seal(dek.as_ref(), &aad, &payload_json);
                let conn = self.conn.as_ref().unwrap();
                conn.execute(
                    "UPDATE entries SET domain = ?1, url = ?2, title = ?3, username = ?4, has_totp = ?5, updated_at = ?6, blob = ?7 WHERE id = ?8",
                    params![
                        domain,
                        payload.url,
                        payload.title,
                        username,
                        if totp.is_empty() { 0 } else { 1 },
                        now,
                        blob,
                        id
                    ],
                )
                .map_err(|e| format!("保存条目失败: {e}"))?;
                (id, ca)
            }
            None => {
                let id = new_id("ve");
                let aad = Self::entry_aad(&id, &domain);
                let blob = seal(dek.as_ref(), &aad, &payload_json);
                let conn = self.conn.as_ref().unwrap();
                conn.execute(
                    "INSERT INTO entries (id, domain, url, title, username, has_totp, created_at, updated_at, last_used_at, blob)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
                    params![
                        id,
                        domain,
                        payload.url,
                        payload.title,
                        username,
                        if totp.is_empty() { 0 } else { 1 },
                        now,
                        now,
                        blob
                    ],
                )
                .map_err(|e| format!("保存条目失败: {e}"))?;
                (id, now)
            }
        };
        self.get_entry(&id).map(|_| {
            // 复用刚写入的记录；避免在闭包里再借用 self。
            ()
        })?;
        Ok(EntryView {
            id,
            domain,
            url: payload.url,
            title: payload.title,
            username,
            password: payload.password,
            totp,
            notes: payload.notes,
            has_totp: !payload.totp.is_empty(),
            created_at,
            updated_at: now,
            last_used_at: 0,
        })
    }

    pub fn delete_entry(&mut self, id: &str) -> Result<(), String> {
        self.ensure_conn()?;
        self.require_dek()?;
        if let Some(conn) = self.conn.as_ref() {
            let n = conn
                .execute("DELETE FROM entries WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("条目不存在".into());
            }
        }
        Ok(())
    }

    pub fn totp_for_entry(&mut self, id: &str) -> Result<OtpNow, String> {
        let e = self.get_entry(id)?;
        if e.totp.is_empty() {
            return Err("该条目未配置 TOTP".into());
        }
        let (code, remaining, period) = totp_now(&e.totp, crypto::unix_now())?;
        Ok(OtpNow {
            code,
            remaining,
            period,
        })
    }

    pub fn touch_entry(&mut self, id: &str) {
        if let Some(conn) = self.conn.as_ref() {
            let _ = conn.execute(
                "UPDATE entries SET last_used_at = ?1 WHERE id = ?2",
                params![now_ms(), id],
            );
        }
    }

    /// 查询可用于某个页面主机的条目（按域名规则匹配，含当前 TOTP）。
    pub fn entries_for_host(&mut self, host: &str) -> Result<Vec<AutofillEntry>, String> {
        let all = self.list_entries()?;
        let mut out = Vec::new();
        for e in all {
            if !domain_matches(&e.domain, host) {
                continue;
            }
            let otp = if e.totp.is_empty() {
                None
            } else {
                totp_now(&e.totp, crypto::unix_now()).ok().map(|x| x.0)
            };
            out.push(AutofillEntry {
                id: e.id,
                username: e.username,
                password: e.password,
                domain: e.domain,
                otp,
            });
        }
        Ok(out)
    }

    /// 找出同站点同用户名的已有条目。
    pub fn find_entry(&mut self, domain: &str, username: &str) -> Result<Option<EntryView>, String> {
        if !self.is_unlocked() {
            return Ok(None);
        }
        let all = self.list_entries()?;
        Ok(all
            .into_iter()
            .find(|e| e.domain == domain && e.username == username))
    }

    /// 保存/更新导入或自动填充的条目，返回 (新增数, 更新数)。
    pub fn import_entry(&mut self, e: &import::ImportEntry) -> Result<bool, String> {
        let domain = normalize_site(&e.domain)?;
        let username = e.username.trim().to_string();
        if e.password.is_empty() && e.totp.trim().is_empty() {
            return Err("缺少密码".into());
        }
        // 已存在则更新（同站点同用户名）
        let existing_id = if self.is_unlocked() {
            let conn = self.conn.as_ref().unwrap();
            conn.query_row(
                "SELECT id FROM entries WHERE domain = ?1 AND username = ?2 LIMIT 1",
                params![domain, username],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
        } else {
            None
        };
        let draft = EntryDraft {
            id: existing_id.clone(),
            domain,
            url: e.url.clone(),
            title: e.title.clone(),
            username,
            password: e.password.clone(),
            totp: e.totp.clone(),
            notes: e.notes.clone(),
        };
        self.save_entry(&draft)?;
        Ok(existing_id.is_some())
    }
}

// ---------------------------------------------------------------------------
// 域名规范化 / 匹配（纯函数，单测覆盖）
// ---------------------------------------------------------------------------

/// 把用户输入或 URL 规范成可匹配的主机名：小写、去 scheme/路径/端口、去 `www.`。
pub fn normalize_site(input: &str) -> Result<String, String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err("请输入站点域名".into());
    }
    let candidate = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let host = match url::Url::parse(&candidate) {
        Ok(u) => u.host_str().map(|s| s.to_string()),
        Err(_) => None,
    };
    let host = host.or_else(|| {
        // 容忍 "example.com/path" 等
        let s = raw.split('/').next().unwrap_or(raw);
        let s = s.split('|').next().unwrap_or(s);
        let s = s.split(':').next().unwrap_or(s);
        if s.is_empty() {
            None
        } else {
            Some(s.to_string())
        }
    });
    let host = host.ok_or_else(|| "无法识别站点域名".to_string())?;
    let mut h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(stripped) = h.strip_prefix("www.") {
        h = stripped.to_string();
    }
    if h.is_empty() || h.contains(char::is_whitespace) {
        return Err("无法识别站点域名".into());
    }
    Ok(h)
}

/// 条目域名是否匹配页面主机：精确匹配或条目域名是页面主机的后缀
/// （`example.com` 匹配 `login.example.com` 与 `www.example.com`）。
pub fn domain_matches(entry_domain: &str, page_host: &str) -> bool {
    let mut page = page_host.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(s) = page.strip_prefix("www.") {
        page = s.to_string();
    }
    let mut ed = entry_domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(s) = ed.strip_prefix("www.") {
        ed = s.to_string();
    }
    if ed.is_empty() || page.is_empty() {
        return false;
    }
    if page == ed {
        return true;
    }
    page.len() > ed.len() && page.ends_with(&format!(".{ed}"))
}

// ---------------------------------------------------------------------------
// Shell 级命令（IPC / bridge 调用入口）
// ---------------------------------------------------------------------------

pub fn status(shell: &Shell) -> VaultStatus {
    let st = shell.state();
    let mut core = st.0.lock().unwrap();
    core.vault.status()
}

pub fn emit_changed(shell: &Shell) {
    let s = status(shell);
    shell.emit("vault-changed", s);
}

fn incognito_blocked(shell: &Shell) -> bool {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    core.in_incognito()
}

fn err_if_incognito(shell: &Shell) -> Result<(), String> {
    if incognito_blocked(shell) {
        Err("无痕工作区不提供密码保险库".into())
    } else {
        Ok(())
    }
}

pub fn cmd_setup(shell: &Shell, password: &str) -> Result<String, String> {
    err_if_incognito(shell)?;
    let recovery = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.setup(password)?
    };
    emit_changed(shell);
    Ok(recovery)
}

pub fn cmd_unlock(shell: &Shell, password: &str) -> Result<VaultStatus, String> {
    err_if_incognito(shell)?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.unlock_with_password(password)?;
    }
    emit_changed(shell);
    Ok(status(shell))
}

pub fn cmd_unlock_recovery(shell: &Shell, code: &str) -> Result<VaultStatus, String> {
    err_if_incognito(shell)?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.unlock_with_recovery(code)?;
    }
    emit_changed(shell);
    Ok(status(shell))
}

/// 通过系统钥匙串 / Windows Hello 解锁。系统验证对话框弹出期间不持 Core 锁，
/// 避免阻塞外壳 UI 事件。
pub fn cmd_unlock_os(shell: &Shell) -> Result<VaultStatus, String> {
    err_if_incognito(shell)?;
    let (token, wrap) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.vault.os_unlock_material()?
    };
    let lk = platform::load_local_key(&token)?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.complete_os_unlock(lk.as_ref(), &wrap)?;
    }
    emit_changed(shell);
    Ok(status(shell))
}

pub fn cmd_lock(shell: &Shell) -> VaultStatus {
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.lock();
    }
    emit_changed(shell);
    shell.emit("vault-locked", ());
    status(shell)
}

pub fn cmd_list(shell: &Shell) -> Result<Vec<EntryView>, String> {
    err_if_incognito(shell)?;
    let st = shell.state();
    let mut core = st.0.lock().unwrap();
    core.vault.list_entries()
}

pub fn cmd_save_entry(shell: &Shell, draft: EntryDraft) -> Result<EntryView, String> {
    err_if_incognito(shell)?;
    let view = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.save_entry(&draft)?
    };
    emit_changed(shell);
    Ok(view)
}

pub fn cmd_delete_entry(shell: &Shell, id: &str) -> Result<(), String> {
    err_if_incognito(shell)?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.delete_entry(id)?;
    }
    emit_changed(shell);
    Ok(())
}

pub fn cmd_totp(shell: &Shell, id: &str) -> Result<OtpNow, String> {
    err_if_incognito(shell)?;
    let st = shell.state();
    let mut core = st.0.lock().unwrap();
    core.vault.totp_for_entry(id)
}

pub fn cmd_generate_password(length: usize, upper: bool, lower: bool, digits: bool, symbols: bool) -> Result<String, String> {
    generate_password(&GenOptions {
        length,
        upper,
        lower,
        digits,
        symbols,
    })
}

pub fn cmd_set_auto_lock(shell: &Shell, minutes: u32) -> VaultStatus {
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.set_auto_lock_minutes(minutes);
    }
    emit_changed(shell);
    status(shell)
}

pub fn cmd_change_password(shell: &Shell, old: &str, new: &str) -> Result<VaultStatus, String> {
    err_if_incognito(shell)?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.change_master_password(old, new)?;
    }
    emit_changed(shell);
    Ok(status(shell))
}

pub fn cmd_regenerate_recovery(shell: &Shell) -> Result<String, String> {
    err_if_incognito(shell)?;
    let code = {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.regenerate_recovery()?
    };
    emit_changed(shell);
    Ok(code)
}

pub fn cmd_os_enable(shell: &Shell) -> Result<VaultStatus, String> {
    err_if_incognito(shell)?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.os_enable()?;
    }
    emit_changed(shell);
    Ok(status(shell))
}

pub fn cmd_os_disable(shell: &Shell) -> Result<VaultStatus, String> {
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.os_disable();
    }
    emit_changed(shell);
    Ok(status(shell))
}

pub fn cmd_export(shell: &Shell, passphrase: &str) -> Result<String, String> {
    err_if_incognito(shell)?;
    let entries = cmd_list(shell)?;
    let plain: Vec<import::PlainExportEntry> = entries
        .into_iter()
        .map(|e| import::PlainExportEntry {
            domain: e.domain,
            url: e.url,
            title: e.title,
            username: e.username,
            password: e.password,
            totp: e.totp,
            notes: e.notes,
            created_at: e.created_at,
            updated_at: e.updated_at,
        })
        .collect();
    let text = import::export_encrypted(&plain, passphrase)?;
    let dir = crate::browser::downloads_dir(shell);
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建下载目录: {e}"))?;
    let stamp = chrono_like_stamp();
    let mut path = dir.join(format!("pinea-vault-export-{stamp}.json"));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("pinea-vault-export-{stamp}-{n}.json"));
        n += 1;
    }
    std::fs::write(&path, text).map_err(|e| format!("写入导出文件失败: {e}"))?;
    Ok(path.to_string_lossy().to_string())
}

fn chrono_like_stamp() -> String {
    let ms = now_ms();
    let secs = ms / 1000;
    let days = secs / 86400;
    // 简单 civil-from-days 转换（UTC），避免为文件名引入时间库
    let (y, m, d) = civil_from_days(days);
    let rem = secs % 86400;
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    // Howard Hinnant's civil_from_days algorithm
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn cmd_import(
    shell: &Shell,
    content: &str,
    passphrase: Option<&str>,
) -> Result<import::ImportReport, String> {
    err_if_incognito(shell)?;
    if !status(shell).unlocked {
        return Err("请先解锁保险库再导入".into());
    }
    let parsed = import::parse_import(content, passphrase)?;
    let mut report = import::ImportReport {
        source: parsed.source.clone(),
        imported: 0,
        updated: 0,
        skipped: parsed.skipped,
        warnings: parsed.warnings.clone(),
    };
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        for (idx, e) in parsed.entries.iter().enumerate() {
            match core.vault.import_entry(e) {
                Ok(true) => report.updated += 1,
                Ok(false) => report.imported += 1,
                Err(err) => {
                    report.skipped += 1;
                    if report.warnings.len() < 20 {
                        report.warnings
                            .push(format!("第 {} 条跳过：{}", idx + 1, err));
                    }
                }
            }
        }
    }
    emit_changed(shell);
    Ok(report)
}

/// 自动锁定巡检（由 GC 每 4 秒调用）。
pub fn tick(shell: &Shell) {
    // 调试版自动化 E2E（隔离环境可能处于锁屏会话）可跳过自动锁定，
    // 否则设置/解锁后下一次 tick 会立刻按「锁屏」把保险库锁回去。
    #[cfg(debug_assertions)]
    if std::env::var_os("PINEA_E2E_NO_AUTOLOCK").is_some() {
        return;
    }
    let now = now_ms();
    let mut should_lock = false;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if !core.vault.is_unlocked() {
            core.vault.last_tick_at = now;
            return;
        }
        let gap = now - core.vault.last_tick_at;
        core.vault.last_tick_at = now;
        if platform::screen_locked() {
            should_lock = true;
        } else if gap > 90_000 {
            // 休眠/唤醒或长时间挂起：锁上
            should_lock = true;
        } else {
            let minutes = core.vault.auto_lock_minutes();
            if minutes > 0 && platform::idle_seconds() >= minutes as u64 * 60 {
                should_lock = true;
            }
        }
    }
    if should_lock {
        cmd_lock(shell);
    }
}

/// 尝试用系统钥匙串静默解锁（供自动填充链路在已绑定时调用；系统提示由平台决定）。
pub fn try_os_unlock(shell: &Shell) -> Result<(), String> {
    let (token, wrap) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        core.vault.os_unlock_material()?
    };
    let lk = platform::load_local_key(&token)?;
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        core.vault.complete_os_unlock(lk.as_ref(), &wrap)?;
    }
    emit_changed(shell);
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::import::ImportEntry;

    fn tmp_vault() -> (Vault, tempdir::PathBufLike) {
        let dir = std::env::temp_dir().join(format!("pinea-vault-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (Vault::new(Some(dir.join("vault.db"))), tempdir::PathBufLike(dir))
    }

    // 极简的临时目录守卫，避免引入 tempfile crate。
    pub mod tempdir {
        pub struct PathBufLike(pub std::path::PathBuf);
        impl Drop for PathBufLike {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn setup_unlocks_and_roundtrips_entries() {
        let (mut v, _dir) = tmp_vault();
        let rec = v.setup("correct horse battery").unwrap();
        assert!(rec.contains('-'));
        assert!(v.is_unlocked());
        let e = v
            .save_entry(&EntryDraft {
                domain: "https://www.Example.com/login".into(),
                username: " alice ".into(),
                password: "s3cret!pass".into(),
                totp: "JBSWY3DPEHPK3PXP".into(),
                notes: "note".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(e.domain, "example.com");
        assert_eq!(e.username, "alice");
        assert!(e.has_totp);
        let list = v.list_entries().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].password, "s3cret!pass");
        assert!(list[0].totp.starts_with("JBSWY3DPEHPK3PXP"));
        // 更新同站点同用户名不会新增重复条目
        let e2 = v
            .save_entry(&EntryDraft {
                domain: "example.com".into(),
                username: "alice".into(),
                password: "newpass".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(e2.id, e.id);
        assert_eq!(v.list_entries().unwrap().len(), 1);
        assert_eq!(v.list_entries().unwrap()[0].password, "newpass");
        // 条目密文中不出现明文密码
        let blob: Vec<u8> = v
            .conn
            .as_ref()
            .unwrap()
            .query_row("SELECT blob FROM entries LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert!(!String::from_utf8_lossy(&blob).contains("newpass"));
    }

    #[test]
    fn master_password_recovery_and_lock() {
        let (mut v, _dir) = tmp_vault();
        let rec = v.setup("master-pass-1").unwrap();
        v.lock();
        assert!(v.unlock_with_password("wrong").is_err());
        v.unlock_with_password("master-pass-1").unwrap();
        assert!(v.is_unlocked());
        v.lock();
        // 恢复码解锁（忽略大小写和连字符）
        v.unlock_with_recovery(&rec.to_lowercase()).unwrap();
        assert!(v.is_unlocked());
        // 改主密码后旧密码失效、新密码可解、恢复码仍有效
        v.change_master_password("master-pass-1", "master-pass-2").unwrap();
        v.lock();
        assert!(v.unlock_with_password("master-pass-1").is_err());
        v.unlock_with_password("master-pass-2").unwrap();
        v.lock();
        v.unlock_with_recovery(&rec).unwrap();
        // 重新生成恢复码后旧码失效
        let rec2 = v.regenerate_recovery().unwrap();
        assert_ne!(rec, rec2);
        v.lock();
        assert!(v.unlock_with_recovery(&rec).is_err());
        v.unlock_with_recovery(&rec2).unwrap();
    }

    #[test]
    fn backoff_after_repeated_failures() {
        let (mut v, _dir) = tmp_vault();
        v.setup("master-pass-1").unwrap();
        v.lock();
        for _ in 0..5 {
            let _ = v.unlock_with_password("bad");
        }
        let err = v.unlock_with_password("master-pass-1").unwrap_err();
        assert!(err.contains("尝试次数过多"));
    }

    #[test]
    fn auto_lock_minutes_validation() {
        let (mut v, _dir) = tmp_vault();
        v.setup("master-pass-1").unwrap();
        assert_eq!(v.auto_lock_minutes(), 15);
        v.set_auto_lock_minutes(30);
        assert_eq!(v.auto_lock_minutes(), 30);
        v.set_auto_lock_minutes(7);
        assert_eq!(v.auto_lock_minutes(), 15);
        v.set_auto_lock_minutes(0);
        assert_eq!(v.auto_lock_minutes(), 0);
    }

    #[test]
    fn import_dedupes_by_domain_and_username() {
        let (mut v, _dir) = tmp_vault();
        v.setup("master-pass-1").unwrap();
        let e = ImportEntry {
            domain: "example.com".into(),
            url: "https://example.com".into(),
            title: "Example".into(),
            username: "bob".into(),
            password: "pw1".into(),
            totp: String::new(),
            notes: String::new(),
        };
        assert!(!v.import_entry(&e).unwrap());
        let mut e2 = e.clone();
        e2.password = "pw2".into();
        assert!(v.import_entry(&e2).unwrap());
        let all = v.list_entries().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].password, "pw2");
    }

    #[test]
    fn entries_for_host_matches_subdomains() {
        let (mut v, _dir) = tmp_vault();
        v.setup("master-pass-1").unwrap();
        v.save_entry(&EntryDraft {
            domain: "example.com".into(),
            username: "a".into(),
            password: "p".into(),
            ..Default::default()
        })
        .unwrap();
        v.save_entry(&EntryDraft {
            domain: "other.org".into(),
            username: "b".into(),
            password: "q".into(),
            ..Default::default()
        })
        .unwrap();
        let got = v.entries_for_host("login.example.com").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].username, "a");
        assert!(v.entries_for_host("notexample.com").unwrap().is_empty());
        assert!(v.entries_for_host("example.com.evil.net").unwrap().is_empty());
    }

    #[test]
    fn domain_normalization_and_matching() {
        assert_eq!(normalize_site("https://www.Example.com:443/a/b").unwrap(), "example.com");
        assert_eq!(normalize_site("example.com/path").unwrap(), "example.com");
        assert_eq!(normalize_site("  Sub.Example.COM. ").unwrap(), "sub.example.com");
        assert!(normalize_site("").is_err());
        assert!(domain_matches("example.com", "www.example.com"));
        assert!(domain_matches("example.com", "a.b.example.com"));
        assert!(domain_matches("example.com", "example.com"));
        assert!(!domain_matches("example.com", "notexample.com"));
        assert!(!domain_matches("login.example.com", "example.com"));
        assert!(domain_matches("example.com", "EXAMPLE.COM."));
    }

    #[test]
    fn locked_vault_refuses_entry_access() {
        let (mut v, _dir) = tmp_vault();
        v.setup("master-pass-1").unwrap();
        v.lock();
        assert!(v.list_entries().is_err());
        assert!(v.save_entry(&EntryDraft::default()).is_err());
    }
}
