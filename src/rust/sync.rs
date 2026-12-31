//! WebDAV 端到端加密同步（design.md §8，2026-12-27 定版）。
//!
//! - 存储：用户自备 WebDAV（国内预设坚果云、海外 Nextcloud/ownCloud/
//!   Koofr，同一代码路径）；松针不运营同步服务器、不做账号体系。
//! - 加密：随机同步密钥加密全部批次/快照（XChaCha20-Poly1305，复用
//!   vault crypto）；同步密钥由与保险库相同的主密码 Argon2id 派生
//!   KEK 包裹，恢复码可作第二包裹。WebDAV 上只有密文 + 包裹 meta。
//! - 合并：本地变更以差分方式生成字段级事件（设备 ID + Lamport 逻辑
//!   时钟），远端事件按字段 LWW 合并，删除走墓碑；树移动只改
//!   group_id/parent_id 字段，不会因整行 LWW 丢掉其他字段修改。
//! - 文件布局：`pinea-sync/meta.json`（包裹信息，明文）、
//!   `batch-{device}-{seq}.enc`（事件批次）、
//!   `snapshot-{device}-{seq}.enc`（全量快照 + 字段戳，带 schema 版本）。
//!   批次过多时写快照并清理已被快照覆盖的旧批次。
//! - 节奏：启动自动解锁后做一次完整同步（拉取 + 推送）；运行期本地
//!   差分每 5 秒检查，有变更防抖 5 秒后只推送，不做定时远端轮询；远端
//!   拉取仅在启动、配置/解锁首同步与用户手动「立即同步」时执行。失败
//!   按 1 分钟起、最长 15 分钟退避。同步密钥由系统钥匙串托管（macOS Keychain / Windows
//!   DPAPI，与保险库 DEK 同级），首次设置/加入时输一次主密码，此后
//!   启动无感知自动同步；主密码仍是跨设备恢复根。用户主动暂停同步
//!   会清除本机钥匙串包裹，下次需主密码重新开启。

pub mod webdav;

use crate::db::{now_ms, set_setting};
use crate::shell::Shell;
use crate::vault::crypto::{self, KdfParams, KEY_LEN, SALT_LEN};
use crate::vault::platform;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use webdav::{DavClient, DavConfig};
use zeroize::Zeroizing;

pub const SCHEMA_VERSION: u32 = 1;
const SYNC_DIR: &str = "pinea-sync";
const AAD_BATCH: &[u8] = b"pinea-sync:batch:v1";
const AAD_SNAPSHOT: &[u8] = b"pinea-sync:snapshot:v1";
const AAD_KEY_WRAP: &[u8] = b"pinea-sync:key-wrap:v1";
const AAD_KEY_RECOVERY: &[u8] = b"pinea-sync:key-recovery:v1";
const AAD_CRED: &[u8] = b"pinea-sync:webdav-cred:v1";
const SNAPSHOT_BATCH_THRESHOLD: usize = 20;
const HISTORY_SYNC_DAYS: i64 = 90;

/// 后台调度：每 5 秒只做本地差分；本地变更防抖 5 秒后推送。
/// 远端拉取不做定时轮询，只在启动、配置/解锁首同步与用户手动同步时进行。
/// 推送失败按 1 分钟起、最长 15 分钟退避。
const BACKGROUND_TICK: std::time::Duration = std::time::Duration::from_secs(5);
/// 未配置同步时的兜底探测间隔。设置页保存 WebDAV 配置会直接建立会话，
/// 不需要靠这里的轮询发现；30 秒一次只为兜住运行期外部写入钥匙串包裹。
const BACKGROUND_TICK_UNCONFIGURED: std::time::Duration = std::time::Duration::from_secs(30);
const LOCAL_DEBOUNCE_MS: i64 = 5_000;
const RETRY_BASE_MS: i64 = 60 * 1000;
const RETRY_MAX_MS: i64 = 15 * 60 * 1000;

/// 同步的设置键白名单（模块配置随设置走；设备本地项不同步）。
const SYNC_SETTING_KEYS: &[&str] = &[
    "loaded_cap",
    "warm_min",
    "cold_min",
    "cache_quota_mb",
    "whitelist",
    "search_engine",
    "history_days",
    "font_size",
    "adblock_enabled",
    "adblock_allowlist",
];

fn b64(v: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(v)
}
fn b64d(s: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|e| format!("密文格式错误: {e}"))
}

/// 会话态：解锁后驻内存的同步密钥与 WebDAV 凭据。锁屏/手动锁定即清零
/// （Zeroizing 负责擦除密钥字节）。
struct Session {
    key: Zeroizing<[u8; KEY_LEN]>,
    dav: DavConfig,
}
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// 单飞锁：同一时刻只允许一个同步周期。后台循环、启动自动同步、
/// 设置页「立即同步」和「开启同步」后的首同步共用，避免并发写批次。
static SYNC_RUNNING: AtomicBool = AtomicBool::new(false);
/// 当前同步阶段（无同步时为空），供设置页轮询展示进度。
static SYNC_PHASE: Mutex<String> = Mutex::new(String::new());

fn set_sync_phase(phase: &str) {
    if let Ok(mut p) = SYNC_PHASE.lock() {
        p.clear();
        p.push_str(phase);
    }
}

fn current_sync_phase() -> String {
    SYNC_PHASE.lock().map(|p| p.clone()).unwrap_or_default()
}

/// 释放顺序：先清阶段再释放运行标志，避免 UI 看到「未同步」却残留旧阶段。
struct SyncRunGuard;
impl SyncRunGuard {
    fn acquire() -> Option<Self> {
        if SYNC_RUNNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            Some(SyncRunGuard)
        } else {
            None
        }
    }
}
impl Drop for SyncRunGuard {
    fn drop(&mut self) {
        set_sync_phase("");
        SYNC_RUNNING.store(false, Ordering::Release);
    }
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct SyncStatus {
    pub configured: bool,
    pub unlocked: bool,
    /// 本机钥匙串包裹是否在（启动自动解锁、无感知同步）。
    pub auto_unlock: bool,
    pub preset: String,
    pub base_url: String,
    pub username: String,
    pub device_id: String,
    pub history_enabled: bool,
    pub last_sync_at: i64,
    pub last_error: String,
    pub pending_events: i64,
    /// 是否正在同步（含后台循环/首同步），用于跨开关设置页展示状态与防重复触发。
    pub syncing: bool,
    /// 当前同步阶段（仅在 syncing 时非空）。
    pub sync_phase: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SyncEvent {
    pub device: String,
    pub lamport: u64,
    pub ts: i64,
    pub entity: String,
    pub id: String,
    /// 字段级变更；deleted=true 时为空。
    #[serde(default)]
    pub fields: Map<String, Value>,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Batch {
    schema: u32,
    device: String,
    events: Vec<SyncEvent>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Snapshot {
    schema: u32,
    device: String,
    lamport: u64,
    /// entity -> id -> fields
    entities: BTreeMap<String, BTreeMap<String, Map<String, Value>>>,
    /// (entity, id, field, lamport, device)
    stamps: Vec<(String, String, String, u64, String)>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct SyncMeta {
    v: u32,
    salt: String,
    params: String,
    wrapped_key: String,
    #[serde(default)]
    recovery_salt: String,
    #[serde(default)]
    recovery_wrapped_key: String,
    created_at: i64,
}

// ---------------------------------------------------------------------------
// 本地状态表（主库内，与业务表同事务域）
// ---------------------------------------------------------------------------

fn ensure_tables(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_meta (
            key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS sync_shadow (
            entity TEXT NOT NULL, id TEXT NOT NULL, fields TEXT NOT NULL,
            PRIMARY KEY (entity, id));
         CREATE TABLE IF NOT EXISTS sync_stamps (
            entity TEXT NOT NULL, id TEXT NOT NULL, field TEXT NOT NULL,
            lamport INTEGER NOT NULL, device TEXT NOT NULL,
            PRIMARY KEY (entity, id, field));
         CREATE TABLE IF NOT EXISTS sync_seen (
            file TEXT PRIMARY KEY, seen_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS sync_outbox (
            seq INTEGER PRIMARY KEY AUTOINCREMENT, event TEXT NOT NULL);",
    )
    .map_err(|e| e.to_string())
}

fn meta_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM sync_meta WHERE key=?1", params![key], |r| {
        r.get(0)
    })
    .optional()
    .ok()
    .flatten()
}

fn meta_set(conn: &Connection, key: &str, value: &str) {
    let _ = conn.execute(
        "INSERT INTO sync_meta (key,value) VALUES (?1,?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    );
}

fn setting_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM settings WHERE key=?1", params![key], |r| {
        r.get(0)
    })
    .optional()
    .ok()
    .flatten()
}

fn device_id(conn: &Connection) -> String {
    if let Some(id) = meta_get(conn, "device_id") {
        return id;
    }
    let id = format!("dev-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
    meta_set(conn, "device_id", &id);
    id
}

fn lamport_now(conn: &Connection) -> u64 {
    meta_get(conn, "lamport")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn lamport_tick(conn: &Connection) -> u64 {
    let next = lamport_now(conn) + 1;
    meta_set(conn, "lamport", &next.to_string());
    next
}

fn lamport_observe(conn: &Connection, seen: u64) {
    if seen > lamport_now(conn) {
        meta_set(conn, "lamport", &seen.to_string());
    }
}

// ---------------------------------------------------------------------------
// 实体快照（本地 DB -> 同步实体）
// ---------------------------------------------------------------------------

type EntityMap = BTreeMap<String, BTreeMap<String, Map<String, Value>>>;

fn fields_of(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// 读取当前应同步的全部实体。vault 条目为密文行；无痕数据不在库中，
/// 天然不参与同步。
fn collect_entities(
    conn: &Connection,
    vault_entries: Vec<(String, String, String, String, String, bool, i64, i64, String)>,
    vault_wraps: Option<Value>,
    history_enabled: bool,
) -> Result<EntityMap, String> {
    let mut out: EntityMap = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT id,name,color,isolated,sort FROM workspaces")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let map = out.entry("workspace".into()).or_default();
        for row in rows {
            let (id, name, color, isolated, sort) = row.map_err(|e| e.to_string())?;
            map.insert(
                id,
                fields_of(vec![
                    ("name", json!(name)),
                    ("color", json!(color)),
                    ("isolated", json!(isolated)),
                    ("sort", json!(sort)),
                ]),
            );
        }
    }
    {
        let mut stmt = conn
            .prepare("SELECT id,workspace_id,name,kind,sort,collapsed FROM groups")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let map = out.entry("group".into()).or_default();
        for row in rows {
            let (id, ws, name, kind, sort, collapsed) = row.map_err(|e| e.to_string())?;
            map.insert(
                id,
                fields_of(vec![
                    ("workspace_id", json!(ws)),
                    ("name", json!(name)),
                    ("kind", json!(kind)),
                    ("sort", json!(sort)),
                    ("collapsed", json!(collapsed)),
                ]),
            );
        }
    }
    {
        let mut stmt = conn
            .prepare(
                "SELECT id,workspace_id,group_id,parent_id,kind,collapsed,url,title,state,pinned,retained,zoom,created_at,archived_at FROM nodes",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, i64>(10)?,
                    r.get::<_, f64>(11)?,
                    r.get::<_, i64>(12)?,
                    r.get::<_, Option<i64>>(13)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let map = out.entry("node".into()).or_default();
        for row in rows {
            let (id, ws, gid, parent, kind, collapsed, url, title, state, pinned, retained, zoom, created, archived) =
                row.map_err(|e| e.to_string())?;
            // 活跃/温存是设备本地状态：同步只带 archived 与否。
            let sync_state = if state == "archived" { "archived" } else { "cold" };
            map.insert(
                id,
                fields_of(vec![
                    ("workspace_id", json!(ws)),
                    ("group_id", json!(gid)),
                    ("parent_id", json!(parent)),
                    ("kind", json!(kind)),
                    ("collapsed", json!(collapsed)),
                    ("url", json!(url)),
                    ("title", json!(title)),
                    ("state", json!(sync_state)),
                    ("pinned", json!(pinned)),
                    ("retained", json!(retained)),
                    ("zoom", json!(zoom)),
                    ("created_at", json!(created)),
                    ("archived_at", json!(archived)),
                ]),
            );
        }
    }
    {
        let map = out.entry("setting".into()).or_default();
        for key in SYNC_SETTING_KEYS {
            if let Some(v) = setting_get(conn, key) {
                map.insert(key.to_string(), fields_of(vec![("value", json!(v))]));
            }
        }
    }
    {
        let map = out.entry("vault_entry".into()).or_default();
        for (id, domain, url, title, username, has_totp, ca, ua, blob) in vault_entries {
            map.insert(
                id,
                fields_of(vec![
                    ("domain", json!(domain)),
                    ("url", json!(url)),
                    ("title", json!(title)),
                    ("username", json!(username)),
                    ("has_totp", json!(has_totp)),
                    ("created_at", json!(ca)),
                    ("updated_at", json!(ua)),
                    ("blob", json!(blob)),
                ]),
            );
        }
        if let Some(wraps) = vault_wraps {
            out.entry("vault_wraps".into())
                .or_default()
                .insert("main".into(), fields_of(vec![("wraps", wraps)]));
        }
    }
    if history_enabled {
        let cutoff = now_ms() - HISTORY_SYNC_DAYS * 86_400_000;
        let mut stmt = conn
            .prepare(
                "SELECT norm_url,url,title,MAX(visited_at) FROM history
                 WHERE visited_at>=?1 AND norm_url!='' GROUP BY norm_url",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let map = out.entry("history".into()).or_default();
        for row in rows {
            let (norm, url, title, visited) = row.map_err(|e| e.to_string())?;
            map.insert(
                norm,
                fields_of(vec![
                    ("url", json!(url)),
                    ("title", json!(title)),
                    ("visited_at", json!(visited)),
                ]),
            );
        }
    }
    Ok(out)
}

fn load_shadow(conn: &Connection) -> EntityMap {
    let mut out: EntityMap = BTreeMap::new();
    let Ok(mut stmt) = conn.prepare("SELECT entity,id,fields FROM sync_shadow") else {
        return out;
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) else {
        return out;
    };
    for row in rows.flatten() {
        if let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(&row.2) {
            out.entry(row.0).or_default().insert(row.1, fields);
        }
    }
    out
}

fn save_shadow(conn: &Connection, entities: &EntityMap) {
    let _ = conn.execute("DELETE FROM sync_shadow", []);
    for (entity, map) in entities {
        for (id, fields) in map {
            let _ = conn.execute(
                "INSERT INTO sync_shadow (entity,id,fields) VALUES (?1,?2,?3)",
                params![entity, id, Value::Object(fields.clone()).to_string()],
            );
        }
    }
}

/// 差分当前实体与影子（上次合并后状态），生成字段级事件并写入 outbox。
/// 返回新事件数。离线时事件留在 outbox，联网推送后清空。
fn diff_and_enqueue(conn: &Connection, current: &EntityMap) -> Result<usize, String> {
    let shadow = load_shadow(conn);
    let device = device_id(conn);
    let mut events: Vec<SyncEvent> = Vec::new();
    let mut entities: HashSet<&String> = HashSet::new();
    entities.extend(current.keys());
    entities.extend(shadow.keys());
    for entity in entities {
        let cur_map = current.get(entity);
        let old_map = shadow.get(entity);
        let mut ids: HashSet<&String> = HashSet::new();
        if let Some(m) = cur_map {
            ids.extend(m.keys());
        }
        if let Some(m) = old_map {
            ids.extend(m.keys());
        }
        for id in ids {
            let cur = cur_map.and_then(|m| m.get(id));
            let old = old_map.and_then(|m| m.get(id));
            match (cur, old) {
                (Some(cur), Some(old)) if cur == old => {}
                (Some(cur), old) => {
                    let mut changed = Map::new();
                    for (k, v) in cur {
                        if old.and_then(|o| o.get(k)) != Some(v) {
                            changed.insert(k.clone(), v.clone());
                        }
                    }
                    if !changed.is_empty() {
                        events.push(SyncEvent {
                            device: device.clone(),
                            lamport: 0, // 下方统一打戳
                            ts: now_ms(),
                            entity: entity.clone(),
                            id: id.clone(),
                            fields: changed,
                            deleted: false,
                        });
                    }
                }
                (None, Some(_)) => {
                    events.push(SyncEvent {
                        device: device.clone(),
                        lamport: 0,
                        ts: now_ms(),
                        entity: entity.clone(),
                        id: id.clone(),
                        fields: Map::new(),
                        deleted: true,
                    });
                }
                (None, None) => {}
            }
        }
    }
    // 历史关闭时 shadow 里可能残留 history 实体：不生成删除事件，
    // 避免把其他设备历史误删。collect 不含 history 时跳过该实体差分。
    events.retain(|e| !(e.entity == "history" && !current.contains_key("history")));
    for ev in &mut events {
        ev.lamport = lamport_tick(conn);
        let json = serde_json::to_string(ev).map_err(|e| e.to_string())?;
        conn.execute("INSERT INTO sync_outbox (event) VALUES (?1)", params![json])
            .map_err(|e| e.to_string())?;
        record_stamps(conn, ev);
    }
    if !events.is_empty() {
        // 影子推进到当前状态（history 关闭时保留旧 history 影子）。
        let mut merged = current.clone();
        if !merged.contains_key("history") {
            if let Some(h) = shadow.get("history") {
                merged.insert("history".into(), h.clone());
            }
        }
        save_shadow(conn, &merged);
    }
    Ok(events.len())
}

fn record_stamps(conn: &Connection, ev: &SyncEvent) {
    if ev.deleted {
        let _ = conn.execute(
            "INSERT INTO sync_stamps (entity,id,field,lamport,device) VALUES (?1,?2,'__deleted',?3,?4)
             ON CONFLICT(entity,id,field) DO UPDATE SET lamport=excluded.lamport, device=excluded.device",
            params![ev.entity, ev.id, ev.lamport as i64, ev.device],
        );
    } else {
        for field in ev.fields.keys() {
            let _ = conn.execute(
                "INSERT INTO sync_stamps (entity,id,field,lamport,device) VALUES (?1,?2,?3,?4,?5)
                 ON CONFLICT(entity,id,field) DO UPDATE SET lamport=excluded.lamport, device=excluded.device",
                params![ev.entity, ev.id, field, ev.lamport as i64, ev.device],
            );
        }
    }
}

fn stamp_of(conn: &Connection, entity: &str, id: &str, field: &str) -> Option<(u64, String)> {
    conn.query_row(
        "SELECT lamport,device FROM sync_stamps WHERE entity=?1 AND id=?2 AND field=?3",
        params![entity, id, field],
        |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?)),
    )
    .optional()
    .ok()
    .flatten()
}

/// 合并远端事件到影子与字段戳。返回真正改变了状态的实体集合
/// (entity,id)，供调用方落库。字段级 LWW：(lamport, device) 大者胜；
/// 墓碑与字段事件同规则比较，复活需字段戳新于墓碑。
fn merge_events(
    conn: &Connection,
    shadow: &mut EntityMap,
    events: &[SyncEvent],
) -> HashSet<(String, String)> {
    let mut changed: HashSet<(String, String)> = HashSet::new();
    let mut sorted: Vec<&SyncEvent> = events.iter().collect();
    sorted.sort_by(|a, b| (a.lamport, &a.device).cmp(&(b.lamport, &b.device)));
    for ev in sorted {
        lamport_observe(conn, ev.lamport);
        let tomb = stamp_of(conn, &ev.entity, &ev.id, "__deleted");
        if ev.deleted {
            let wins = tomb
                .as_ref()
                .map(|(l, d)| (ev.lamport, &ev.device) > (*l, d))
                .unwrap_or(true);
            if wins {
                record_stamps(conn, ev);
                if shadow
                    .get_mut(&ev.entity)
                    .map(|m| m.remove(&ev.id).is_some())
                    .unwrap_or(false)
                {
                    changed.insert((ev.entity.clone(), ev.id.clone()));
                }
            }
            continue;
        }
        // 墓碑更新则整条事件作废（删除后未复活）。
        if let Some((tl, td)) = &tomb {
            if (ev.lamport, &ev.device) <= (*tl, td) {
                continue;
            }
        }
        let entry = shadow
            .entry(ev.entity.clone())
            .or_default()
            .entry(ev.id.clone())
            .or_default();
        let mut applied = Map::new();
        for (field, value) in &ev.fields {
            let cur = stamp_of(conn, &ev.entity, &ev.id, field);
            let wins = cur
                .as_ref()
                .map(|(l, d)| (ev.lamport, &ev.device) > (*l, d))
                .unwrap_or(true);
            if wins {
                entry.insert(field.clone(), value.clone());
                applied.insert(field.clone(), value.clone());
            }
        }
        if !applied.is_empty() {
            let stamp_ev = SyncEvent {
                fields: applied,
                ..ev.clone()
            };
            record_stamps(conn, &stamp_ev);
            changed.insert((ev.entity.clone(), ev.id.clone()));
        }
    }
    changed
}

// ---------------------------------------------------------------------------
// 影子 -> 本地 DB 落库（仅合并改变的实体）
// ---------------------------------------------------------------------------

fn s(fields: &Map<String, Value>, k: &str) -> String {
    fields
        .get(k)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}
fn i(fields: &Map<String, Value>, k: &str) -> i64 {
    fields.get(k).and_then(|v| v.as_i64()).unwrap_or(0)
}
fn f(fields: &Map<String, Value>, k: &str) -> f64 {
    fields.get(k).and_then(|v| v.as_f64()).unwrap_or(1.0)
}

fn apply_changed(
    shell: &Shell,
    shadow: &EntityMap,
    changed: &HashSet<(String, String)>,
) -> Result<(), String> {
    // 顺序：workspace -> group -> node -> setting -> vault -> history，
    // 删除逆序，避免外键式悬空（本库无 FK，但 UI 树组装依赖父级存在）。
    let order = ["workspace", "group", "node", "setting", "vault_wraps", "vault_entry", "history"];
    let st = shell.state();
    let mut core = st.0.lock().unwrap();
    for entity in order {
        for (e, id) in changed.iter().filter(|(e, _)| e == entity) {
            let fields = shadow.get(e).and_then(|m| m.get(id));
            match (e.as_str(), fields) {
                ("workspace", Some(fl)) => {
                    let _ = core.db.execute(
                        "INSERT INTO workspaces (id,name,color,isolated,sort,created_at) VALUES (?1,?2,?3,?4,?5,?6)
                         ON CONFLICT(id) DO UPDATE SET name=excluded.name,color=excluded.color,isolated=excluded.isolated,sort=excluded.sort",
                        params![id, s(fl,"name"), s(fl,"color"), i(fl,"isolated"), i(fl,"sort"), now_ms()],
                    );
                }
                ("workspace", None) => {
                    let _ = core.db.execute("DELETE FROM workspaces WHERE id=?1", params![id]);
                }
                ("group", Some(fl)) => {
                    let _ = core.db.execute(
                        "INSERT INTO groups (id,workspace_id,name,kind,sort,collapsed,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)
                         ON CONFLICT(id) DO UPDATE SET workspace_id=excluded.workspace_id,name=excluded.name,kind=excluded.kind,sort=excluded.sort,collapsed=excluded.collapsed",
                        params![id, s(fl,"workspace_id"), s(fl,"name"), s(fl,"kind"), i(fl,"sort"), i(fl,"collapsed"), now_ms()],
                    );
                }
                ("group", None) => {
                    let _ = core.db.execute("DELETE FROM groups WHERE id=?1", params![id]);
                }
                ("node", Some(fl)) => {
                    let url = s(fl, "url");
                    let norm = crate::db::normalize_url(&url);
                    let parent = fl.get("parent_id").and_then(|v| v.as_str()).map(|x| x.to_string());
                    let archived = fl.get("archived_at").and_then(|v| v.as_i64());
                    // 已加载标签不被远端状态打回冷存：本地 state 为
                    // active/warm 时保留，只更新描述字段。
                    let _ = core.db.execute(
                        "INSERT INTO nodes (id,workspace_id,group_id,parent_id,kind,collapsed,url,norm_url,title,state,pinned,retained,zoom,created_at,accessed_at,archived_at)
                         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
                         ON CONFLICT(id) DO UPDATE SET workspace_id=excluded.workspace_id,group_id=excluded.group_id,
                           parent_id=excluded.parent_id,kind=excluded.kind,collapsed=excluded.collapsed,
                           url=excluded.url,norm_url=excluded.norm_url,title=excluded.title,
                           state=CASE WHEN nodes.state IN ('active','warm') AND excluded.state='cold' THEN nodes.state ELSE excluded.state END,
                           pinned=excluded.pinned,retained=excluded.retained,zoom=excluded.zoom,archived_at=excluded.archived_at",
                        params![id, s(fl,"workspace_id"), s(fl,"group_id"), parent, s(fl,"kind"), i(fl,"collapsed"),
                                url, norm, s(fl,"title"), s(fl,"state"), i(fl,"pinned"), i(fl,"retained"),
                                f(fl,"zoom"), i(fl,"created_at"), now_ms(), archived],
                    );
                }
                ("node", None) => {
                    // 本机正打开的标签被远端删除：先关 webview 再删行，
                    // 避免运行时引用悬空。简化：仅删行，运行时标签在
                    // 下次快照组装时因无行而消失；webview 由 GC 回收。
                    let _ = core.db.execute("DELETE FROM nodes WHERE id=?1", params![id]);
                    core.tabs.remove(id);
                }
                ("setting", Some(fl)) => {
                    let _ = set_setting(&core.db, id, &s(fl, "value"));
                }
                ("setting", None) => {
                    let _ = core.db.execute("DELETE FROM settings WHERE key=?1", params![id]);
                }
                ("vault_wraps", Some(fl)) => {
                    if let Some(wraps) = fl.get("wraps") {
                        let _ = core.vault.import_wraps(wraps);
                    }
                }
                ("vault_entry", Some(fl)) => {
                    let _ = core.vault.apply_raw_entry(
                        id,
                        &s(fl, "domain"),
                        &s(fl, "url"),
                        &s(fl, "title"),
                        &s(fl, "username"),
                        fl.get("has_totp").and_then(|v| v.as_bool()).unwrap_or(false),
                        i(fl, "created_at"),
                        i(fl, "updated_at"),
                        &s(fl, "blob"),
                    );
                }
                ("vault_entry", None) => {
                    let _ = core.vault.delete_raw_entry(id);
                }
                ("history", Some(fl)) => {
                    let url = s(fl, "url");
                    let visited = i(fl, "visited_at");
                    let exists: bool = core
                        .db
                        .query_row(
                            "SELECT COUNT(*) FROM history WHERE norm_url=?1 AND visited_at=?2",
                            params![id, visited],
                            |r| r.get::<_, i64>(0),
                        )
                        .unwrap_or(0)
                        > 0;
                    if !exists {
                        let domain = url::Url::parse(&url)
                            .ok()
                            .and_then(|u| u.host_str().map(|h| h.to_string()))
                            .unwrap_or_default();
                        let _ = core.db.execute(
                            "INSERT INTO history (url,title,visited_at,norm_url,domain) VALUES (?1,?2,?3,?4,?5)",
                            params![url, s(fl,"title"), visited, id, domain],
                        );
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 同步周期：拉取合并 -> 差分推送 -> 必要时快照压缩
// ---------------------------------------------------------------------------

fn params_str(p: KdfParams) -> String {
    format!("m={},t={},p={}", p.m_cost, p.t_cost, p.p_cost)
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

fn encrypt_json(key: &[u8], aad: &[u8], v: &impl Serialize) -> Result<Vec<u8>, String> {
    let plain = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    Ok(crypto::seal(key, aad, &plain))
}
fn decrypt_json<T: for<'de> Deserialize<'de>>(
    key: &[u8],
    aad: &[u8],
    blob: &[u8],
) -> Result<T, String> {
    let plain = crypto::open(key, aad, blob)?;
    serde_json::from_slice(&plain).map_err(|e| format!("同步数据格式错误: {e}"))
}

fn batch_seq(conn: &Connection) -> u64 {
    let next = meta_get(conn, "batch_seq")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0)
        + 1;
    meta_set(conn, "batch_seq", &next.to_string());
    next
}

/// 扫描本地变更并写入 outbox；返回 (本次新入队事件数, outbox 待推送事件数)。
/// 只操作本地数据库，不访问网络。
fn scan_local_changes(shell: &Shell) -> Result<(usize, usize), String> {
    let st = shell.state();
    let mut core = st.0.lock().unwrap();
    ensure_tables(&core.db)?;
    let history_enabled = meta_get(&core.db, "history_enabled").as_deref() == Some("1");
    let vault_entries = core.vault.export_raw_entries().unwrap_or_default();
    let vault_wraps = core.vault.export_wraps();
    let current = collect_entities(&core.db, vault_entries, vault_wraps, history_enabled)?;
    let new_events = diff_and_enqueue(&core.db, &current)?;
    let pending = core
        .db
        .query_row("SELECT COUNT(*) FROM sync_outbox", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0);
    Ok((new_events, pending.max(0) as usize))
}

/// 后台调度判定：到退避时间前不跑；有待推送变更且防抖结束后才推送。
/// 无本地变更时不触发任何同步（远端拉取仅由启动/手动触发）。
fn should_run_cycle(now: i64, pending: usize, last_change_at: i64, retry_at: i64) -> bool {
    if now < retry_at || pending == 0 {
        return false;
    }
    last_change_at == 0 || now - last_change_at >= LOCAL_DEBOUNCE_MS
}

/// 同步模式：Full 拉取远端并推送本地变更（启动、手动同步、配置首同步）；
/// PushOnly 只推送本地变更，不拉取（后台被动同步，避免定时拉取）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum SyncMode {
    Full,
    PushOnly,
}

/// 一次完整同步（拉取 + 推送）。调用方保证 SESSION 已解锁。
/// 已有同步在跑时不重复触发，直接返回当前状态（syncing=true）。
pub fn sync_now(shell: &Shell) -> Result<SyncStatus, String> {
    run_sync(shell, SyncMode::Full)
}

/// 只推送本地变更，不拉取远端；供后台被动同步使用。
pub fn push_now(shell: &Shell) -> Result<SyncStatus, String> {
    run_sync(shell, SyncMode::PushOnly)
}

fn run_sync(shell: &Shell, mode: SyncMode) -> Result<SyncStatus, String> {
    let (key, dav_cfg) = {
        let sess = SESSION.lock().unwrap();
        let sess = sess.as_ref().ok_or("同步未解锁，请先输入主密码")?;
        (Zeroizing::new(*sess.key), sess.dav.clone())
    };
    let Some(_guard) = SyncRunGuard::acquire() else {
        return Ok(status(shell));
    };
    set_sync_phase(if mode == SyncMode::Full { "连接远端" } else { "扫描本地变更" });
    let client = DavClient::new(dav_cfg);
    let result = sync_cycle(shell, &client, key.as_ref(), mode);
    // 记录状态（成功/失败都写，供设置页展示）。
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        match &result {
            Ok(()) => {
                meta_set(&core.db, "last_sync_at", &now_ms().to_string());
                meta_set(&core.db, "last_error", "");
            }
            Err(e) => meta_set(&core.db, "last_error", e),
        }
    }
    drop(_guard);
    result?;
    crate::browser::emit_state(shell);
    crate::vault::emit_changed(shell);
    Ok(status(shell))
}

fn sync_cycle(shell: &Shell, client: &DavClient, key: &[u8], mode: SyncMode) -> Result<(), String> {
    let device = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        ensure_tables(&core.db)?;
        device_id(&core.db)
    };
    if mode == SyncMode::Full {
    set_sync_phase("检查同步目录");
    client.mkcol(SYNC_DIR)?;
    set_sync_phase("读取远端清单");
    let files = client.list(SYNC_DIR)?;

    // 1) 拉取：先最新快照（若比本地影子新），再未见批次。
    set_sync_phase("拉取远端变更");
    let mut snapshots: Vec<&String> = files
        .iter()
        .filter(|f| f.starts_with("snapshot-") && f.ends_with(".enc"))
        .collect();
    snapshots.sort();
    let batches: Vec<&String> = files
        .iter()
        .filter(|f| f.starts_with("batch-") && f.ends_with(".enc"))
        .collect();

    let mut shadow = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        load_shadow(&core.db)
    };
    let mut changed: HashSet<(String, String)> = HashSet::new();

    if let Some(latest) = snapshots.last() {
        let seen = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            meta_get(&core.db, "applied_snapshot").as_deref() == Some(latest.as_str())
        };
        if !seen {
            if let Some(blob) = client.get(&format!("{SYNC_DIR}/{latest}"))? {
                let snap: Snapshot = decrypt_json(key, AAD_SNAPSHOT, &blob)?;
                if snap.schema > SCHEMA_VERSION {
                    return Err("同步数据版本比当前松针新，请先升级松针".into());
                }
                // 快照作为一批全字段事件合并（戳来自快照内 stamps）。
                let stamp_map: HashMap<(String, String, String), (u64, String)> = snap
                    .stamps
                    .iter()
                    .map(|(e, id, f, l, d)| ((e.clone(), id.clone(), f.clone()), (*l, d.clone())))
                    .collect();
                let mut events = Vec::new();
                for (entity, map) in &snap.entities {
                    for (id, fields) in map {
                        // 按字段戳分组，保留原始 (lamport, device)。
                        let mut by_stamp: HashMap<(u64, String), Map<String, Value>> =
                            HashMap::new();
                        for (field, value) in fields {
                            let stamp = stamp_map
                                .get(&(entity.clone(), id.clone(), field.clone()))
                                .cloned()
                                .unwrap_or((snap.lamport, snap.device.clone()));
                            by_stamp
                                .entry(stamp)
                                .or_default()
                                .insert(field.clone(), value.clone());
                        }
                        for ((lamport, dev), flds) in by_stamp {
                            events.push(SyncEvent {
                                device: dev,
                                lamport,
                                ts: 0,
                                entity: entity.clone(),
                                id: id.clone(),
                                fields: flds,
                                deleted: false,
                            });
                        }
                    }
                }
                // 快照中的墓碑戳也要合并。
                for (e, id, field, lamport, dev) in &snap.stamps {
                    if field == "__deleted" {
                        events.push(SyncEvent {
                            device: dev.clone(),
                            lamport: *lamport,
                            ts: 0,
                            entity: e.clone(),
                            id: id.clone(),
                            fields: Map::new(),
                            deleted: true,
                        });
                    }
                }
                {
                    let st = shell.state();
                    let core = st.0.lock().unwrap();
                    changed.extend(merge_events(&core.db, &mut shadow, &events));
                    meta_set(&core.db, "applied_snapshot", latest);
                }
            }
        }
    }

    for file in &batches {
        let seen = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            core.db
                .query_row("SELECT COUNT(*) FROM sync_seen WHERE file=?1", params![file], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap_or(0)
                > 0
        };
        if seen {
            continue;
        }
        let Some(blob) = client.get(&format!("{SYNC_DIR}/{file}"))? else {
            continue;
        };
        let batch: Batch = decrypt_json(key, AAD_BATCH, &blob)?;
        if batch.schema > SCHEMA_VERSION {
            return Err("同步数据版本比当前松针新，请先升级松针".into());
        }
        let st = shell.state();
        let core = st.0.lock().unwrap();
        changed.extend(merge_events(&core.db, &mut shadow, &batch.events));
        let _ = core.db.execute(
            "INSERT OR IGNORE INTO sync_seen (file,seen_at) VALUES (?1,?2)",
            params![file, now_ms()],
        );
    }

    set_sync_phase("合并变更");
    if !changed.is_empty() {
        apply_changed(shell, &shadow, &changed)?;
        let st = shell.state();
        let core = st.0.lock().unwrap();
        save_shadow(&core.db, &shadow);
    }
    } else {
        // 仅推送：不读取/拉取远端，只确保同步目录存在后上传本地批次。
        set_sync_phase("检查同步目录");
        client.mkcol(SYNC_DIR)?;
    }

    // 2) 差分本地变更 -> outbox -> 推送批次。
    set_sync_phase("扫描本地变更");
    scan_local_changes(shell)?;
    let pending = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let mut stmt = core
            .db
            .prepare("SELECT seq,event FROM sync_outbox ORDER BY seq")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut pending = Vec::new();
        for row in rows {
            let (seq, json) = row.map_err(|e| e.to_string())?;
            if let Ok(ev) = serde_json::from_str::<SyncEvent>(&json) {
                pending.push((seq, ev));
            }
        }
        pending
    };

    if !pending.is_empty() {
        set_sync_phase("上传变更");
        let seq = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            batch_seq(&core.db)
        };
        let batch = Batch {
            schema: SCHEMA_VERSION,
            device: device.clone(),
            events: pending.iter().map(|(_, e)| e.clone()).collect(),
        };
        let name = format!("batch-{device}-{seq}.enc");
        client.put(&format!("{SYNC_DIR}/{name}"), &encrypt_json(key, AAD_BATCH, &batch)?)?;
        let st = shell.state();
        let core = st.0.lock().unwrap();
        for (seq_id, _) in &pending {
            let _ = core
                .db
                .execute("DELETE FROM sync_outbox WHERE seq=?1", params![seq_id]);
        }
        let _ = core.db.execute(
            "INSERT OR IGNORE INTO sync_seen (file,seen_at) VALUES (?1,?2)",
            params![name, now_ms()],
        );
    }

    // 3) 批次过多 -> 写快照并清理旧批次/旧快照（保留最新一份）。
    // 仅完整同步（启动/手动）执行，后台推送不动远端已有文件。
    if mode == SyncMode::Full {
    set_sync_phase("整理远端文件");
    let files = client.list(SYNC_DIR)?;
    let batch_files: Vec<&String> = files
        .iter()
        .filter(|f| f.starts_with("batch-") && f.ends_with(".enc"))
        .collect();
    if batch_files.len() > SNAPSHOT_BATCH_THRESHOLD {
        let snap = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            let shadow = load_shadow(&core.db);
            let mut stmt = core
                .db
                .prepare("SELECT entity,id,field,lamport,device FROM sync_stamps")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)? as u64,
                        r.get::<_, String>(4)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            let mut stamps = Vec::new();
            for row in rows {
                stamps.push(row.map_err(|e| e.to_string())?);
            }
            Snapshot {
                schema: SCHEMA_VERSION,
                device: device.clone(),
                lamport: lamport_now(&core.db),
                entities: shadow,
                stamps,
            }
        };
        let seq = {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            batch_seq(&core.db)
        };
        let name = format!("snapshot-{device}-{seq}.enc");
        client.put(
            &format!("{SYNC_DIR}/{name}"),
            &encrypt_json(key, AAD_SNAPSHOT, &snap)?,
        )?;
        // 快照已覆盖全部批次内容，删除旧批次与旧快照。
        for f in &files {
            if (f.starts_with("batch-") || f.starts_with("snapshot-")) && f != &name {
                let _ = client.delete(&format!("{SYNC_DIR}/{f}"));
            }
        }
        let st = shell.state();
        let core = st.0.lock().unwrap();
        meta_set(&core.db, "applied_snapshot", &name);
        let _ = core.db.execute("DELETE FROM sync_seen", []);
        let _ = core.db.execute(
            "INSERT OR IGNORE INTO sync_seen (file,seen_at) VALUES (?1,?2)",
            params![name, now_ms()],
        );
    }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 设置 / 解锁 / 状态（IPC 命令面）
// ---------------------------------------------------------------------------

pub fn status(shell: &Shell) -> SyncStatus {
    let syncing = SYNC_RUNNING.load(Ordering::Acquire);
    let phase = if syncing {
        current_sync_phase()
    } else {
        String::new()
    };
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let _ = ensure_tables(&core.db);
    SyncStatus {
        configured: setting_get(&core.db, "sync_base_url").is_some(),
        unlocked: SESSION.lock().unwrap().is_some(),
        auto_unlock: meta_get(&core.db, "sync_key_os_backend").is_some(),
        preset: setting_get(&core.db, "sync_preset").unwrap_or_default(),
        base_url: setting_get(&core.db, "sync_base_url").unwrap_or_default(),
        username: setting_get(&core.db, "sync_username").unwrap_or_default(),
        device_id: device_id(&core.db),
        history_enabled: meta_get(&core.db, "history_enabled").as_deref() == Some("1"),
        last_sync_at: meta_get(&core.db, "last_sync_at")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        last_error: meta_get(&core.db, "last_error").unwrap_or_default(),
        pending_events: core
            .db
            .query_row("SELECT COUNT(*) FROM sync_outbox", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0),
        syncing,
        sync_phase: phase,
    }
}

/// 把同步密钥交给系统钥匙串托管，token（Windows DPAPI 密文，macOS
/// 为空）存本地 meta。失败不阻塞同步本身，只是下次启动仍需主密码。
fn persist_os_wrap(shell: &Shell, key: &[u8]) {
    match platform::store_sync_key(key) {
        Ok(token) => {
            let st = shell.state();
            let core = st.0.lock().unwrap();
            let _ = ensure_tables(&core.db);
            meta_set(&core.db, "sync_key_os_backend", platform::os_backend());
            meta_set(&core.db, "sync_key_os_token", &b64(&token));
        }
        Err(e) => eprintln!("pinea: sync keychain wrap failed: {e}"),
    }
}

fn clear_os_wrap(shell: &Shell) {
    platform::delete_sync_key();
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let _ = ensure_tables(&core.db);
    let _ = core.db.execute(
        "DELETE FROM sync_meta WHERE key IN ('sync_key_os_backend','sync_key_os_token')",
        [],
    );
}

/// 启动自动解锁：钥匙串包裹在则无感知恢复会话。包裹失效（条目被删/
/// 换系统账号）时清掉标记，回到设置页输主密码的回退路径。
fn try_auto_unlock(shell: &Shell) -> bool {
    if SESSION.lock().unwrap().is_some() {
        return true;
    }
    let (base_url, username, token) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        // 未配置同步时 sync_meta 表还不存在，`meta_get` 直接返回 None；
        // 先查这里可以省掉每 5 秒一轮的建表语句（建表只在配置/解锁路径做）。
        let Some(backend) = meta_get(&core.db, "sync_key_os_backend") else {
            return false;
        };
        if backend != platform::os_backend() || backend.is_empty() {
            return false;
        }
        (
            setting_get(&core.db, "sync_base_url"),
            setting_get(&core.db, "sync_username").unwrap_or_default(),
            meta_get(&core.db, "sync_key_os_token").unwrap_or_default(),
        )
    };
    let Some(base_url) = base_url else { return false };
    let Ok(token) = b64d(&token) else {
        clear_os_wrap(shell);
        return false;
    };
    let Ok(key) = platform::load_sync_key(&token) else {
        clear_os_wrap(shell);
        return false;
    };
    let dav_password = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let Some(sealed) = meta_get(&core.db, "dav_password_sealed") else {
            return false;
        };
        let Ok(plain) = b64d(&sealed).and_then(|b| crypto::open(key.as_ref(), AAD_CRED, &b))
        else {
            clear_os_wrap(shell);
            return false;
        };
        match String::from_utf8(plain) {
            Ok(v) => v,
            Err(_) => return false,
        }
    };
    *SESSION.lock().unwrap() = Some(Session {
        key,
        dav: DavConfig {
            base_url,
            username,
            password: dav_password,
        },
    });
    true
}

pub fn cmd_test_connection(base_url: String, username: String, password: String) -> Result<(), String> {
    DavClient::new(DavConfig {
        base_url,
        username,
        password,
    })
    .test_connection()
}

/// 保存 WebDAV 配置并解锁同步：
/// - 远端无 meta.json：首次设置，生成同步密钥，主密码包裹后上传；
///   若保险库已初始化，主密码必须与保险库一致（一套主密码）。
/// - 远端有 meta.json：用主密码（或恢复码）解包裹同步密钥。
/// WebDAV 应用密码以同步密钥加密后存本地设置，解锁后后台可自动同步。
pub fn cmd_configure_and_unlock(
    shell: &Shell,
    preset: String,
    base_url: String,
    username: String,
    dav_password: String,
    master_password: String,
    recovery_code: Option<String>,
    history_enabled: bool,
) -> Result<SyncStatus, String> {
    if base_url.trim().is_empty() || username.trim().is_empty() || dav_password.is_empty() {
        return Err("请填写 WebDAV 地址、账号与应用密码".into());
    }
    if master_password.is_empty() && recovery_code.as_deref().unwrap_or("").is_empty() {
        return Err("请输入主密码（与保险库相同）".into());
    }
    // 保险库已初始化时，主密码必须一致。
    if !master_password.is_empty() {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if core.vault.is_initialized() && !core.vault.verify_master_password(&master_password)? {
            return Err("主密码与保险库不一致，同步与保险库共用一套主密码".into());
        }
    }
    let dav = DavConfig {
        base_url: base_url.trim().trim_end_matches('/').to_string(),
        username: username.trim().to_string(),
        password: dav_password.clone(),
    };
    let client = DavClient::new(dav.clone());
    client.test_connection()?;
    client.mkcol(SYNC_DIR)?;
    let meta_blob = client.get(&format!("{SYNC_DIR}/meta.json"))?;
    #[allow(unused_assignments)]
    let mut meta_cache_json = String::new();
    let key: Zeroizing<[u8; KEY_LEN]> = match meta_blob {
        Some(blob) => {
            let meta: SyncMeta =
                serde_json::from_slice(&blob).map_err(|_| "同步 meta 损坏".to_string())?;
            meta_cache_json = String::from_utf8_lossy(&blob).into_owned();
            if meta.v > SCHEMA_VERSION {
                return Err("同步数据版本比当前松针新，请先升级松针".into());
            }
            if !master_password.is_empty() {
                let kek = crypto::derive_key(
                    master_password.as_bytes(),
                    &b64d(&meta.salt)?,
                    parse_params(&meta.params),
                )?;
                let raw = crypto::open(kek.as_ref(), AAD_KEY_WRAP, &b64d(&meta.wrapped_key)?)
                    .map_err(|_| "主密码不正确，无法解开同步密钥".to_string())?;
                let mut k = Zeroizing::new([0u8; KEY_LEN]);
                if raw.len() != KEY_LEN {
                    return Err("同步密钥损坏".into());
                }
                k.copy_from_slice(&raw);
                k
            } else {
                let code = recovery_code.clone().unwrap_or_default();
                if meta.recovery_wrapped_key.is_empty() {
                    return Err("该同步空间未设置恢复码包裹，请用主密码解锁".into());
                }
                let kek = crypto::recovery_key(
                    &code,
                    &b64d(&meta.recovery_salt)?,
                    parse_params(&meta.params),
                )?;
                let raw = crypto::open(
                    kek.as_ref(),
                    AAD_KEY_RECOVERY,
                    &b64d(&meta.recovery_wrapped_key)?,
                )
                .map_err(|_| "恢复码不正确".to_string())?;
                let mut k = Zeroizing::new([0u8; KEY_LEN]);
                if raw.len() != KEY_LEN {
                    return Err("同步密钥损坏".into());
                }
                k.copy_from_slice(&raw);
                k
            }
        }
        None => {
            if master_password.chars().count() < 8 {
                return Err("主密码至少 8 个字符（与保险库相同）".into());
            }
            let key = crypto::random_key();
            let params = KdfParams::default();
            let salt = crypto::random_bytes(SALT_LEN);
            let kek = crypto::derive_key(master_password.as_bytes(), &salt, params)?;
            let wrapped = crypto::seal(kek.as_ref(), AAD_KEY_WRAP, key.as_ref());
            let (rec_salt, rec_wrapped) = match recovery_code.as_deref() {
                Some(code) if !code.trim().is_empty() => {
                    let rs = crypto::random_bytes(SALT_LEN);
                    let rk = crypto::recovery_key(code, &rs, params)?;
                    (b64(&rs), b64(&crypto::seal(rk.as_ref(), AAD_KEY_RECOVERY, key.as_ref())))
                }
                _ => (String::new(), String::new()),
            };
            let meta = SyncMeta {
                v: SCHEMA_VERSION,
                salt: b64(&salt),
                params: params_str(params),
                wrapped_key: b64(&wrapped),
                recovery_salt: rec_salt,
                recovery_wrapped_key: rec_wrapped,
                created_at: now_ms(),
            };
            let meta_json = serde_json::to_vec(&meta).map_err(|e| e.to_string())?;
            meta_cache_json = String::from_utf8_lossy(&meta_json).into_owned();
            client.put(&format!("{SYNC_DIR}/meta.json"), &meta_json)?;
            key
        }
    };
    // 保存配置；WebDAV 密码以同步密钥加密落盘。
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        ensure_tables(&core.db)?;
        let _ = set_setting(&core.db, "sync_preset", &preset);
        let _ = set_setting(&core.db, "sync_base_url", &dav.base_url);
        let _ = set_setting(&core.db, "sync_username", &dav.username);
        let sealed = crypto::seal(key.as_ref(), AAD_CRED, dav_password.as_bytes());
        meta_set(&core.db, "dav_password_sealed", &b64(&sealed));
        meta_set(&core.db, "meta_cache", &meta_cache_json);
        meta_set(
            &core.db,
            "history_enabled",
            if history_enabled { "1" } else { "0" },
        );
        device_id(&core.db);
    }
    persist_os_wrap(shell, key.as_ref());
    *SESSION.lock().unwrap() = Some(Session { key, dav });
    sync_now(shell)
}

/// 已配置设备：只输主密码解锁（WebDAV 凭据从本地密文恢复）。
pub fn cmd_unlock(shell: &Shell, master_password: String) -> Result<SyncStatus, String> {
    let (base_url, username, preset, history_enabled) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        (
            setting_get(&core.db, "sync_base_url").ok_or("尚未配置同步")?,
            setting_get(&core.db, "sync_username").unwrap_or_default(),
            setting_get(&core.db, "sync_preset").unwrap_or_default(),
            meta_get(&core.db, "history_enabled").as_deref() == Some("1"),
        )
    };
    // 先用主密码解同步密钥需要 WebDAV 密码读 meta —— 凭据本身被同步
    // 密钥加密，鸡生蛋。解法：meta.json 的包裹盐本地留一份副本，
    // 主密码先在本地解出同步密钥，再解 WebDAV 密码。
    let sealed_meta = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        meta_get(&core.db, "meta_cache")
    };
    let Some(sealed_meta) = sealed_meta else {
        return Err("本地无同步密钥缓存，请在设置页重新填写 WebDAV 信息解锁".into());
    };
    let meta: SyncMeta =
        serde_json::from_str(&sealed_meta).map_err(|_| "本地同步缓存损坏".to_string())?;
    let kek = crypto::derive_key(
        master_password.as_bytes(),
        &b64d(&meta.salt)?,
        parse_params(&meta.params),
    )?;
    let raw = crypto::open(kek.as_ref(), AAD_KEY_WRAP, &b64d(&meta.wrapped_key)?)
        .map_err(|_| "主密码不正确".to_string())?;
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    if raw.len() != KEY_LEN {
        return Err("同步密钥损坏".into());
    }
    key.copy_from_slice(&raw);
    let dav_password = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let sealed = meta_get(&core.db, "dav_password_sealed").ok_or("本地无 WebDAV 凭据缓存")?;
        let plain = crypto::open(key.as_ref(), AAD_CRED, &b64d(&sealed)?)?;
        String::from_utf8(plain).map_err(|_| "WebDAV 凭据损坏".to_string())?
    };
    let _ = preset;
    let dav = DavConfig {
        base_url,
        username,
        password: dav_password,
    };
    persist_os_wrap(shell, key.as_ref());
    *SESSION.lock().unwrap() = Some(Session { key, dav });
    let _ = history_enabled;
    sync_now(shell)
}

/// 暂停同步并清除本机免密：清会话密钥 + 删钥匙串包裹，下次开启需
/// 重新输主密码。已同步数据与 WebDAV 配置保留。
pub fn cmd_lock(shell: &Shell) -> SyncStatus {
    *SESSION.lock().unwrap() = None;
    clear_os_wrap(shell);
    status(shell)
}

pub fn cmd_set_history(shell: &Shell, enabled: bool) -> SyncStatus {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let _ = ensure_tables(&core.db);
    meta_set(&core.db, "history_enabled", if enabled { "1" } else { "0" });
    drop(core);
    status(shell)
}

/// 后台循环：启动先尝试钥匙串自动解锁（无感知）并做一次完整同步
/// （拉取远端 + 推送本地）。此后每 5 秒只检查本地差分：有变更防抖后
/// 推送本地批次（不拉取远端）；无变更时不发任何网络请求。未配置/已
/// 暂停时只做自动解锁兜底。远端拉取只在启动与用户手动同步时发生。
pub fn start_background(shell: Shell) {
    std::thread::spawn(move || {
        let mut retry_at = 0i64;
        let mut backoff = RETRY_BASE_MS;
        if try_auto_unlock(&shell) {
            if let Err(e) = sync_now(&shell) {
                eprintln!("pinea: sync startup cycle failed: {e}");
                retry_at = now_ms() + backoff;
                backoff = (backoff * 2).min(RETRY_MAX_MS);
            }
        }
        let mut last_change_at = 0i64;
        loop {
            // 未配置同步时不用每 5 秒醒来一次：本地差分与自动解锁都没有
            // 可做的事情，低频兜底即可。
            let configured = {
                let st = shell.state();
                let core = st.0.lock().unwrap();
                setting_get(&core.db, "sync_base_url").is_some()
            };
            std::thread::sleep(if configured {
                BACKGROUND_TICK
            } else {
                BACKGROUND_TICK_UNCONFIGURED
            });
            if SESSION.lock().unwrap().is_none() {
                // 钥匙串包裹可能在运行期被重新开启（设置页解锁会直接
                // 建会话）；这里只做一次自动解锁重试兜底。
                if !try_auto_unlock(&shell) {
                    last_change_at = 0;
                    continue;
                }
            }
            let now = now_ms();
            if now < retry_at || SYNC_RUNNING.load(Ordering::Acquire) {
                continue;
            }
            let (new_events, pending) = match scan_local_changes(&shell) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("pinea: local sync diff failed: {e}");
                    continue;
                }
            };
            if new_events > 0 {
                last_change_at = now;
            }
            if !should_run_cycle(now, pending, last_change_at, retry_at) {
                continue;
            }
            match push_now(&shell) {
                Ok(_) => {
                    backoff = RETRY_BASE_MS;
                    retry_at = 0;
                    last_change_at = 0;
                }
                Err(e) => {
                    eprintln!("pinea: sync cycle failed: {e}");
                    retry_at = now + backoff;
                    backoff = (backoff * 2).min(RETRY_MAX_MS);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )
        .unwrap();
        ensure_tables(&conn).unwrap();
        conn
    }

    fn ev(device: &str, lamport: u64, entity: &str, id: &str, fields: Map<String, Value>) -> SyncEvent {
        SyncEvent {
            device: device.into(),
            lamport,
            ts: 0,
            entity: entity.into(),
            id: id.into(),
            fields,
            deleted: false,
        }
    }

    #[test]
    fn field_level_merge_keeps_both_edits() {
        // A 改标题、B 移动分组：字段级合并两边都保留，不整行覆盖。
        let conn = mem_conn();
        let mut shadow: EntityMap = BTreeMap::new();
        let base = ev("dev-a", 1, "node", "n1", fields_of(vec![
            ("title", json!("旧标题")), ("group_id", json!("g1")),
        ]));
        merge_events(&conn, &mut shadow, &[base]);
        let rename = ev("dev-a", 2, "node", "n1", fields_of(vec![("title", json!("新标题"))]));
        let mov = ev("dev-b", 2, "node", "n1", fields_of(vec![("group_id", json!("g2"))]));
        merge_events(&conn, &mut shadow, &[rename, mov]);
        let node = &shadow["node"]["n1"];
        assert_eq!(node["title"], json!("新标题"));
        assert_eq!(node["group_id"], json!("g2"));
    }

    #[test]
    fn lww_and_tombstone_and_resurrect() {
        let conn = mem_conn();
        let mut shadow: EntityMap = BTreeMap::new();
        merge_events(&conn, &mut shadow, &[
            ev("dev-a", 5, "node", "n1", fields_of(vec![("title", json!("新"))])),
        ]);
        // 旧戳事件不覆盖。
        merge_events(&conn, &mut shadow, &[
            ev("dev-b", 3, "node", "n1", fields_of(vec![("title", json!("旧"))])),
        ]);
        assert_eq!(shadow["node"]["n1"]["title"], json!("新"));
        // 墓碑删除。
        let del = SyncEvent { deleted: true, ..ev("dev-a", 6, "node", "n1", Map::new()) };
        let changed = merge_events(&conn, &mut shadow, &[del]);
        assert!(changed.contains(&("node".into(), "n1".into())));
        assert!(!shadow["node"].contains_key("n1"));
        // 墓碑之前的字段事件不能复活。
        merge_events(&conn, &mut shadow, &[
            ev("dev-b", 4, "node", "n1", fields_of(vec![("title", json!("诈尸"))])),
        ]);
        assert!(!shadow["node"].contains_key("n1"));
        // 墓碑之后的新事件可以复活。
        merge_events(&conn, &mut shadow, &[
            ev("dev-b", 7, "node", "n1", fields_of(vec![("title", json!("复活"))])),
        ]);
        assert_eq!(shadow["node"]["n1"]["title"], json!("复活"));
    }

    #[test]
    fn diff_generates_field_events_and_deletes() {
        let conn = mem_conn();
        let mut current: EntityMap = BTreeMap::new();
        current.entry("node".into()).or_default().insert(
            "n1".into(),
            fields_of(vec![("title", json!("A")), ("group_id", json!("g1"))]),
        );
        assert_eq!(diff_and_enqueue(&conn, &current).unwrap(), 1);
        // 无变更不产生事件。
        assert_eq!(diff_and_enqueue(&conn, &current).unwrap(), 0);
        // 改一个字段只产生该字段事件。
        current.get_mut("node").unwrap().get_mut("n1").unwrap()
            .insert("title".into(), json!("B"));
        assert_eq!(diff_and_enqueue(&conn, &current).unwrap(), 1);
        let last: String = conn
            .query_row("SELECT event FROM sync_outbox ORDER BY seq DESC LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let parsed: SyncEvent = serde_json::from_str(&last).unwrap();
        assert_eq!(parsed.fields.len(), 1);
        assert_eq!(parsed.fields["title"], json!("B"));
        // 删除产生墓碑事件。
        current.get_mut("node").unwrap().remove("n1");
        assert_eq!(diff_and_enqueue(&conn, &current).unwrap(), 1);
        let last: String = conn
            .query_row("SELECT event FROM sync_outbox ORDER BY seq DESC LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert!(serde_json::from_str::<SyncEvent>(&last).unwrap().deleted);
    }

    #[test]
    fn os_wrap_meta_roundtrip_and_clear() {
        // 钥匙串包裹的本地标记：写入后可读回 token，清除后标记消失，
        // 自动解锁据此回退主密码路径（平台钥匙串本身靠真机验）。
        let conn = mem_conn();
        ensure_tables(&conn).unwrap();
        meta_set(&conn, "sync_key_os_backend", "keychain");
        meta_set(&conn, "sync_key_os_token", &b64(&[1u8, 2, 3]));
        assert_eq!(meta_get(&conn, "sync_key_os_backend").as_deref(), Some("keychain"));
        assert_eq!(b64d(&meta_get(&conn, "sync_key_os_token").unwrap()).unwrap(), vec![1, 2, 3]);
        conn.execute(
            "DELETE FROM sync_meta WHERE key IN ('sync_key_os_backend','sync_key_os_token')",
            [],
        )
        .unwrap();
        assert!(meta_get(&conn, "sync_key_os_backend").is_none());
        assert!(meta_get(&conn, "sync_key_os_token").is_none());
    }

    #[test]
    fn encrypted_batch_roundtrip_and_wrong_key() {
        let key = crypto::random_key();
        let batch = Batch {
            schema: SCHEMA_VERSION,
            device: "dev-a".into(),
            events: vec![ev("dev-a", 1, "node", "n1", fields_of(vec![("title", json!("秘密标题"))]))],
        };
        let blob = encrypt_json(key.as_ref(), AAD_BATCH, &batch).unwrap();
        assert!(!String::from_utf8_lossy(&blob).contains("秘密标题"));
        let back: Batch = decrypt_json(key.as_ref(), AAD_BATCH, &blob).unwrap();
        assert_eq!(back.events.len(), 1);
        let wrong = crypto::random_key();
        assert!(decrypt_json::<Batch>(wrong.as_ref(), AAD_BATCH, &blob).is_err());
    }

    #[test]
    fn two_device_convergence() {
        // 两台设备各自本地差分 -> 交换事件 -> 影子一致。
        let conn_a = mem_conn();
        let conn_b = mem_conn();
        meta_set(&conn_a, "device_id", "dev-a");
        meta_set(&conn_b, "device_id", "dev-b");
        let mut cur_a: EntityMap = BTreeMap::new();
        cur_a.entry("node".into()).or_default().insert(
            "n1".into(),
            fields_of(vec![("title", json!("A的标题")), ("group_id", json!("g1"))]),
        );
        diff_and_enqueue(&conn_a, &cur_a).unwrap();
        let mut cur_b: EntityMap = BTreeMap::new();
        cur_b.entry("node".into()).or_default().insert(
            "n2".into(),
            fields_of(vec![("title", json!("B的标签")), ("group_id", json!("g1"))]),
        );
        diff_and_enqueue(&conn_b, &cur_b).unwrap();
        let drain = |conn: &Connection| -> Vec<SyncEvent> {
            let mut stmt = conn.prepare("SELECT event FROM sync_outbox ORDER BY seq").unwrap();
            stmt.query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .flatten()
                .filter_map(|j| serde_json::from_str(&j).ok())
                .collect()
        };
        let events_a = drain(&conn_a);
        let events_b = drain(&conn_b);
        let mut shadow_a = load_shadow(&conn_a);
        let mut shadow_b = load_shadow(&conn_b);
        merge_events(&conn_a, &mut shadow_a, &events_b);
        merge_events(&conn_b, &mut shadow_b, &events_a);
        assert_eq!(shadow_a, shadow_b);
        assert_eq!(shadow_a["node"].len(), 2);
    }

    #[test]
    fn background_schedule_debounce_and_backoff() {
        let t0 = 1_000_000i64;
        // 无本地变更：不触发任何同步（哪怕很久没同步）。
        assert!(!should_run_cycle(t0, 0, 0, 0));
        // 本地有新变更：防抖期内等一等，满 5 秒推送。
        assert!(!should_run_cycle(t0, 2, t0 - 2_000, 0));
        assert!(should_run_cycle(t0, 2, t0 - LOCAL_DEBOUNCE_MS, 0));
        // 进程重启后 outbox 已有待推送事件（last_change_at=0）：立即推送。
        assert!(should_run_cycle(t0, 1, 0, 0));
        // 失败退避期内即使有待推送也不重试。
        assert!(!should_run_cycle(t0, 1, 0, t0 + 1));
        assert!(should_run_cycle(t0, 1, 0, t0));
    }
}
