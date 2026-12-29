//! AI 接入通道（P1-1 最小闭环，design.md §9.1）。
//!
//! - BYOK：OpenAI 兼容接口（`/chat/completions`，流式 SSE），Base URL 可配
//!   （OpenAI / DeepSeek / 通义等兼容端点）；API Key 经 `secret.rs` 存系统
//!   钥匙串（macOS）或 DPAPI 密文（Windows），不进 SQLite 明文、同步与日志。
//! - 计费来源抽象：`BillingSource` 预留 BYOK 与订阅额度（P1-5）两种来源，
//!   调用层只按枚举记账；订阅分支待 P1-5 落地。
//! - 用量统计：`ai_usage` 逐次记账，token 只取服务端上报的 `usage`（未上报
//!   记 0，不做字符估算）；BYOK 不估算花费、不做预算熔断，花费以服务商账单
//!   为准；设置页按「近 30 天滚动窗口」汇总调用次数与 token。
//! - 网络请求在 IPC 的 blocking 线程池执行（`runtime::spawn_blocking`），
//!   不阻塞 UI 事件循环；流式增量经 `ai-stream` 事件推回外壳 UI。

use crate::db::{get_setting, now_ms, set_setting};
use crate::secret;
use crate::shell::Shell;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader};
use std::time::{Duration, Instant};

pub const SECRET_NAME: &str = "ai_api_key";
/// 用量统计窗口（天）：滚动窗口，不是自然月。
pub const USAGE_WINDOW_DAYS: i64 = 30;
const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
const DEFAULT_MODEL: &str = "gpt-4o-mini";
const MAX_INPUT_CHARS: usize = 200_000;

// ---------------------------------------------------------------------------
// 配置
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct AiConfig {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct AiConfigPatch {
    pub enabled: Option<bool>,
    pub base_url: Option<String>,
    pub model: Option<String>,
}

impl AiConfig {
    pub fn load(db: &Connection) -> AiConfig {
        AiConfig {
            enabled: get_setting(db, "ai_enabled").map(|v| v == "1").unwrap_or(false),
            base_url: get_setting(db, "ai_base_url")
                .map(|v| v.trim().trim_end_matches('/').to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_BASE_URL.to_string()),
            model: get_setting(db, "ai_model")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_MODEL.to_string()),
        }
    }

    pub fn save(db: &Connection, patch: &AiConfigPatch) -> Result<AiConfig, String> {
        let cur = AiConfig::load(db);
        let enabled = patch.enabled.unwrap_or(cur.enabled);
        let base_url = match &patch.base_url {
            Some(v) => normalize_base_url(v)?,
            None => cur.base_url,
        };
        let model = match &patch.model {
            Some(v) => normalize_model(v)?,
            None => cur.model,
        };
        set_setting(db, "ai_enabled", if enabled { "1" } else { "0" })?;
        set_setting(db, "ai_base_url", &base_url)?;
        set_setting(db, "ai_model", &model)?;
        Ok(AiConfig {
            enabled,
            base_url,
            model,
        })
    }
}

fn normalize_base_url(raw: &str) -> Result<String, String> {
    let s = raw.trim().trim_end_matches('/');
    if s.is_empty() {
        return Ok(DEFAULT_BASE_URL.to_string());
    }
    if s.chars().any(|c| c.is_whitespace()) {
        return Err("Base URL 不能包含空白字符".into());
    }
    let lower = s.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("Base URL 需以 http:// 或 https:// 开头".into());
    }
    if s.len() > 500 {
        return Err("Base URL 过长".into());
    }
    Ok(s.to_string())
}

fn normalize_model(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("模型名称不能为空".into());
    }
    if s.chars().count() > 120 {
        return Err("模型名称过长".into());
    }
    Ok(s.to_string())
}

// ---------------------------------------------------------------------------
// 计费来源与用量
// ---------------------------------------------------------------------------

/// 计费来源：BYOK（用户自带 Key）或订阅额度（P1-5 服务端计量）。
/// 当前只落地 BYOK；订阅分支在调用层按同一记账路径接入，避免后加时重构。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BillingSource {
    Byok,
    /// P1-5 订阅额度通道落地后按订阅状态选择；现在只预留记账口径。
    #[allow(dead_code)]
    Subscription,
}

impl BillingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            BillingSource::Byok => "byok",
            BillingSource::Subscription => "subscription",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UsageSummary {
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub calls: i64,
}

/// 近 30 天用量汇总（滚动窗口）。
pub fn usage_summary(db: &Connection) -> UsageSummary {
    let since = now_ms() - USAGE_WINDOW_DAYS * 86_400_000;
    db.query_row(
        "SELECT COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0), \
         COUNT(*) FROM ai_usage WHERE ts >= ?1",
        params![since],
        |r| {
            Ok(UsageSummary {
                prompt_tokens: r.get(0)?,
                completion_tokens: r.get(1)?,
                calls: r.get(2)?,
            })
        },
    )
    .unwrap_or_default()
}

/// 记一次调用用量；`prompt_tokens` / `completion_tokens` 只取服务端 `usage`
/// 上报值，服务端未上报时记 0。
pub fn record_usage(
    db: &Connection,
    model: &str,
    prompt_tokens: i64,
    completion_tokens: i64,
    billing: BillingSource,
    feature: &str,
) -> Result<(), String> {
    db.execute(
        "INSERT INTO ai_usage (ts, model, prompt_tokens, completion_tokens, billing, feature) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            now_ms(),
            model,
            prompt_tokens.max(0),
            completion_tokens.max(0),
            billing.as_str(),
            feature,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 状态（设置页展示）
// ---------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct AiStatus {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub key_configured: bool,
    pub key_backend: String,
    /// 读取密钥失败时的原因（钥匙串/DPAPI 报错）；为空表示读取正常。
    pub key_error: String,
    pub window_days: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub calls: i64,
}

fn build_status(
    db: &Connection,
    cfg: &AiConfig,
    key: Option<&str>,
    key_error: &str,
) -> AiStatus {
    let sum = usage_summary(db);
    AiStatus {
        enabled: cfg.enabled,
        base_url: cfg.base_url.clone(),
        model: cfg.model.clone(),
        key_configured: key.map(|k| !k.trim().is_empty()).unwrap_or(false),
        key_backend: secret::backend().to_string(),
        key_error: key_error.to_string(),
        window_days: USAGE_WINDOW_DAYS,
        prompt_tokens: sum.prompt_tokens,
        completion_tokens: sum.completion_tokens,
        calls: sum.calls,
    }
}

/// 读取当前密钥：`(key, error)`。读取失败不再被吞成「未配置」，便于界面区分
/// 真的没配与钥匙串/DPAPI 解不开。
fn read_key(db: &Connection) -> (Option<String>, String) {
    match secret::get_secret(db, SECRET_NAME) {
        Ok(k) => (k, String::new()),
        Err(e) => (None, e),
    }
}

pub fn status(shell: &Shell) -> AiStatus {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let cfg = AiConfig::load(&core.db);
    let (key, err) = read_key(&core.db);
    build_status(&core.db, &cfg, key.as_deref(), &err)
}

pub fn save_config(shell: &Shell, patch: AiConfigPatch) -> Result<AiStatus, String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    AiConfig::save(&core.db, &patch)?;
    let cfg = AiConfig::load(&core.db);
    let (key, err) = read_key(&core.db);
    Ok(build_status(&core.db, &cfg, key.as_deref(), &err))
}

pub fn save_key(shell: &Shell, key: &str) -> Result<AiStatus, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("API Key 不能为空".into());
    }
    if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("API Key 不能包含空白或控制字符".into());
    }
    if key.chars().count() > 4096 {
        return Err("API Key 过长".into());
    }
    let st = shell.state();
    let core = st.0.lock().unwrap();
    secret::set_secret(&core.db, SECRET_NAME, key)?;
    // 写后回读校验：只有真的能从钥匙串/DPAPI 读回同一份明文才算保存成功，
    // 避免界面显示「已保存」而后续调用又报未配置。
    let (stored, err) = read_key(&core.db);
    if !err.is_empty() {
        return Err(format!("保存后读取密钥失败：{err}"));
    }
    match stored.as_deref().map(str::trim) {
        Some(v) if v == key => {}
        _ => return Err("API Key 写入后未能读回，请检查系统钥匙串/凭据存储".into()),
    }
    let cfg = AiConfig::load(&core.db);
    Ok(build_status(&core.db, &cfg, stored.as_deref(), ""))
}

pub fn clear_key(shell: &Shell) -> Result<AiStatus, String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    secret::delete_secret(&core.db, SECRET_NAME)?;
    let cfg = AiConfig::load(&core.db);
    Ok(build_status(&core.db, &cfg, None, ""))
}

// ---------------------------------------------------------------------------
// 请求构造与 SSE 解析
// ---------------------------------------------------------------------------

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct ChatDone {
    pub ok: bool,
    pub text: String,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub model: String,
}

/// 把配置的 Base URL 规范成 `/chat/completions` 端点：已带完整路径时原样使用，
/// 否则拼上路径（兼容用户只填 `https://host/v1` 或填完整端点两种写法）。
pub fn endpoint(base_url: &str) -> String {
    let b = base_url.trim().trim_end_matches('/');
    if b.ends_with("/chat/completions") {
        b.to_string()
    } else {
        format!("{b}/chat/completions")
    }
}

pub fn request_body(model: &str, messages: &[ChatMessage]) -> serde_json::Value {
    let msgs: Vec<serde_json::Value> = messages
        .iter()
        .map(|m| serde_json::json!({ "role": m.role, "content": m.content }))
        .collect();
    serde_json::json!({
        "model": model,
        "messages": msgs,
        "stream": true,
        "stream_options": { "include_usage": true }
    })
}

#[derive(Debug, PartialEq)]
pub enum SseEvent {
    Delta(String),
    Usage {
        prompt_tokens: i64,
        completion_tokens: i64,
    },
    Error(String),
    Done,
}

/// 解析一行 SSE。`data:` 行可能同时携带 delta 与 usage（非标准但兼容服务
/// 常见），因此返回事件列表；注释行（`:`）、空行与无法解析的行返回空列表。
pub fn parse_sse_line(line: &str) -> Vec<SseEvent> {
    let mut out = Vec::new();
    let trimmed = line.trim();
    let Some(rest) = trimmed.strip_prefix("data:") else {
        return out;
    };
    let data = rest.trim();
    if data.is_empty() {
        return out;
    }
    if data == "[DONE]" {
        out.push(SseEvent::Done);
        return out;
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else {
        return out;
    };
    if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .map(|s| s.to_string())
            .or_else(|| err.as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| err.to_string());
        out.push(SseEvent::Error(msg));
        return out;
    }
    if let Some(content) = v
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("delta"))
        .and_then(|d| d.get("content"))
        .and_then(|c| c.as_str())
    {
        if !content.is_empty() {
            out.push(SseEvent::Delta(content.to_string()));
        }
    }
    if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
        let p = u.get("prompt_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
        let c = u.get("completion_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
        if p > 0 || c > 0 {
            out.push(SseEvent::Usage {
                prompt_tokens: p,
                completion_tokens: c,
            });
        }
    }
    out
}

fn validate_messages(messages: &[ChatMessage]) -> Result<(), String> {
    if messages.is_empty() {
        return Err("消息不能为空".into());
    }
    if messages.len() > 64 {
        return Err("单次请求消息条数过多".into());
    }
    let mut total = 0usize;
    for m in messages {
        match m.role.as_str() {
            "system" | "user" | "assistant" => {}
            other => return Err(format!("不支持的消息角色：{other}")),
        }
        if m.content.trim().is_empty() {
            return Err("消息内容不能为空".into());
        }
        total += m.content.chars().count();
    }
    if total > MAX_INPUT_CHARS {
        return Err(format!("单次请求内容过长（上限 {MAX_INPUT_CHARS} 字符）"));
    }
    Ok(())
}

fn extract_error_message(body: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let e = v.get("error")?;
    if let Some(m) = e.get("message").and_then(|x| x.as_str()) {
        return Some(m.to_string());
    }
    e.as_str().map(|s| s.to_string())
}

fn http_error_message(code: u16, body: &str) -> String {
    let detail = extract_error_message(body).unwrap_or_else(|| {
        let s: String = body.trim().chars().take(200).collect();
        if s.is_empty() {
            "响应为空".into()
        } else {
            s
        }
    });
    match code {
        401 => format!("API Key 无效或已过期（401）：{detail}"),
        403 => format!("没有访问权限（403）：{detail}"),
        404 => format!("接口地址不存在（404），请检查 Base URL：{detail}"),
        429 => format!("请求被限流或额度不足（429）：{detail}"),
        _ => format!("接口返回错误（{code}）：{detail}"),
    }
}

fn emit_delta(shell: &Shell, stream_id: &str, pending: &mut String) {
    if pending.is_empty() {
        return;
    }
    shell.emit(
        "ai-stream",
        serde_json::json!({ "stream_id": stream_id, "delta": pending.as_str() }),
    );
    pending.clear();
}

// ---------------------------------------------------------------------------
// 流式对话
// ---------------------------------------------------------------------------

/// 流式对话：增量经 `ai-stream` 事件推送（`{stream_id, delta}`），结束时返回
/// 汇总（文本 + 服务端上报的 token 用量）。失败返回可展示的错误文案（不含
/// API Key）。
pub fn chat(
    shell: &Shell,
    stream_id: &str,
    messages: Vec<ChatMessage>,
    feature: &str,
) -> Result<ChatDone, String> {
    let feature: String = feature.trim().chars().take(32).collect();
    let feature = if feature.is_empty() {
        "chat".to_string()
    } else {
        feature
    };

    let (cfg, key) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let cfg = AiConfig::load(&core.db);
        let key = secret::get_secret(&core.db, SECRET_NAME)?;
        (cfg, key)
    };

    if !cfg.enabled {
        return Err("AI 助手未启用，请先在设置中开启".into());
    }
    let key = key
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| "尚未配置 API Key，请先在设置中填写".to_string())?;
    validate_messages(&messages)?;

    let url = endpoint(&cfg.base_url);
    let body = request_body(&cfg.model, &messages);
    let body_str = serde_json::to_string(&body).map_err(|e| e.to_string())?;

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(300)))
        .http_status_as_error(false)
        .build()
        .into();

    let mut resp = agent
        .post(&url)
        .header("Authorization", &format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream")
        .send(body_str)
        .map_err(|e| format!("请求失败：{e}"))?;

    let code = resp.status().as_u16();
    if code != 200 {
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(http_error_message(code, &text));
    }

    let mut reader = BufReader::new(resp.body_mut().as_reader());
    let mut line = String::new();
    let mut text = String::new();
    let mut pending = String::new();
    let mut last_flush = Instant::now();
    let mut usage: Option<(i64, i64)> = None;
    let mut saw_done = false;
    loop {
        line.clear();
        let n = match reader.read_line(&mut line) {
            Ok(n) => n,
            Err(e) => {
                emit_delta(shell, stream_id, &mut pending);
                return Err(format!("读取流式响应中断：{e}"));
            }
        };
        if n == 0 {
            break;
        }
        for ev in parse_sse_line(&line) {
            match ev {
                SseEvent::Delta(d) => {
                    text.push_str(&d);
                    pending.push_str(&d);
                    if pending.len() >= 32 || last_flush.elapsed() >= Duration::from_millis(80) {
                        emit_delta(shell, stream_id, &mut pending);
                        last_flush = Instant::now();
                    }
                }
                SseEvent::Usage {
                    prompt_tokens,
                    completion_tokens,
                } => usage = Some((prompt_tokens, completion_tokens)),
                SseEvent::Error(msg) => {
                    emit_delta(shell, stream_id, &mut pending);
                    return Err(format!("模型返回错误：{msg}"));
                }
                SseEvent::Done => saw_done = true,
            }
        }
        if saw_done {
            break;
        }
    }
    emit_delta(shell, stream_id, &mut pending);

    // 只认服务端 usage；未上报时记 0，不做字符估算。
    let (prompt_tokens, completion_tokens) = usage.unwrap_or((0, 0));
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if let Err(e) = record_usage(
            &core.db,
            &cfg.model,
            prompt_tokens,
            completion_tokens,
            BillingSource::Byok,
            &feature,
        ) {
            eprintln!("pinea: ai usage record failed: {e}");
        }
    }
    Ok(ChatDone {
        ok: true,
        text,
        prompt_tokens,
        completion_tokens,
        model: cfg.model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_schema;

    fn mem() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        conn
    }

    fn cfg() -> AiConfig {
        AiConfig {
            enabled: true,
            base_url: DEFAULT_BASE_URL.to_string(),
            model: DEFAULT_MODEL.to_string(),
        }
    }

    #[test]
    fn usage_summary_aggregates_tokens_in_rolling_window() {
        let db = mem();
        // 40 天前的用量不计入窗口。
        db.execute(
            "INSERT INTO ai_usage (ts, model, prompt_tokens, completion_tokens) VALUES (?1, 'm', 5000, 5000)",
            params![now_ms() - 40 * 86_400_000],
        )
        .unwrap();
        let sum = usage_summary(&db);
        assert_eq!(sum.calls, 0);
        assert_eq!(sum.prompt_tokens, 0);

        record_usage(&db, "m", 100, 50, BillingSource::Byok, "test").unwrap();
        record_usage(&db, "m", 0, 0, BillingSource::Byok, "test").unwrap(); // 服务端未上报 usage
        let sum = usage_summary(&db);
        assert_eq!(sum.calls, 2);
        assert_eq!(sum.prompt_tokens, 100);
        assert_eq!(sum.completion_tokens, 50);
    }

    #[test]
    fn status_reports_key_and_usage() {
        let db = mem();
        let cfg = cfg();
        let s = build_status(&db, &cfg, Some("sk-test"), "");
        assert!(s.key_configured);
        assert!(s.key_error.is_empty());
        assert_eq!(s.window_days, USAGE_WINDOW_DAYS);
        assert_eq!(s.calls, 0);
        assert_eq!(s.prompt_tokens, 0);
        assert_eq!(s.completion_tokens, 0);
        let s = build_status(&db, &cfg, None, "");
        assert!(!s.key_configured);
        let s = build_status(&db, &cfg, Some("  "), "");
        assert!(!s.key_configured);
        let s = build_status(&db, &cfg, None, "DPAPI 解密失败");
        assert!(!s.key_configured);
        assert_eq!(s.key_error, "DPAPI 解密失败");
    }

    #[test]
    fn save_config_validates_and_roundtrips() {
        let db = mem();
        let cur = AiConfig::load(&db);
        assert!(!cur.enabled);
        assert_eq!(cur.base_url, DEFAULT_BASE_URL);
        assert_eq!(cur.model, DEFAULT_MODEL);

        let cfg = AiConfig::save(
            &db,
            &AiConfigPatch {
                enabled: Some(true),
                base_url: Some("https://api.deepseek.com/v1/".into()),
                model: Some(" deepseek-chat ".into()),
            },
        )
        .unwrap();
        assert!(cfg.enabled);
        assert_eq!(cfg.base_url, "https://api.deepseek.com/v1");
        assert_eq!(cfg.model, "deepseek-chat");

        let reloaded = AiConfig::load(&db);
        assert_eq!(reloaded.base_url, "https://api.deepseek.com/v1");
        assert_eq!(reloaded.model, "deepseek-chat");

        // 部分更新保留其余字段。
        let cfg = AiConfig::save(
            &db,
            &AiConfigPatch {
                model: Some("deepseek-reasoner".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(cfg.enabled);
        assert_eq!(cfg.model, "deepseek-reasoner");

        assert!(AiConfig::save(
            &db,
            &AiConfigPatch {
                base_url: Some("ftp://x".into()),
                ..Default::default()
            }
        )
        .is_err());
        assert!(AiConfig::save(
            &db,
            &AiConfigPatch {
                model: Some("   ".into()),
                ..Default::default()
            }
        )
        .is_err());

        // 空 Base URL 回到默认值。
        let cfg = AiConfig::save(
            &db,
            &AiConfigPatch {
                base_url: Some("  ".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
    }

    #[test]
    fn endpoint_normalization() {
        assert_eq!(
            endpoint("https://api.openai.com/v1"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            endpoint("https://api.openai.com/v1/"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            endpoint("https://api.openai.com/v1/chat/completions"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            endpoint("https://api.openai.com/v1/chat/completions/"),
            "https://api.openai.com/v1/chat/completions"
        );
    }

    #[test]
    fn request_body_streams_with_usage() {
        let msgs = vec![ChatMessage {
            role: "user".into(),
            content: "hi".into(),
        }];
        let body = request_body("gpt-4o-mini", &msgs);
        assert_eq!(body["model"], "gpt-4o-mini");
        assert_eq!(body["stream"], true);
        assert_eq!(body["stream_options"]["include_usage"], true);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "hi");
    }

    #[test]
    fn sse_parser_handles_delta_usage_done_and_errors() {
        assert_eq!(parse_sse_line(""), vec![]);
        assert_eq!(parse_sse_line(": keep-alive"), vec![]);
        assert_eq!(parse_sse_line("event: message"), vec![]);
        assert_eq!(parse_sse_line("data: "), vec![]);
        assert_eq!(parse_sse_line("data: {broken"), vec![]);
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"content":"你好"}}]}"#),
            vec![SseEvent::Delta("你好".into())]
        );
        assert_eq!(
            parse_sse_line(r#"data:{"choices":[{"delta":{"content":"x"}}]}"#),
            vec![SseEvent::Delta("x".into())]
        );
        // 空 delta（role 首包、finish_reason 尾包）不产生事件。
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"role":"assistant"}}]}"#),
            vec![]
        );
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"content":null},"finish_reason":"stop"}]}"#),
            vec![]
        );
        assert_eq!(
            parse_sse_line(
                r#"data: {"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":5,"total_tokens":17}}"#
            ),
            vec![SseEvent::Usage {
                prompt_tokens: 12,
                completion_tokens: 5
            }]
        );
        // 非标准兼容包：同一行既有 delta 又有 usage。
        assert_eq!(
            parse_sse_line(
                r#"data: {"choices":[{"delta":{"content":"ok"}}],"usage":{"prompt_tokens":3,"completion_tokens":1}}"#
            ),
            vec![
                SseEvent::Delta("ok".into()),
                SseEvent::Usage {
                    prompt_tokens: 3,
                    completion_tokens: 1
                }
            ]
        );
        assert_eq!(parse_sse_line("data: [DONE]"), vec![SseEvent::Done]);
        assert_eq!(
            parse_sse_line(r#"data: {"error":{"message":"rate limited"}}"#),
            vec![SseEvent::Error("rate limited".into())]
        );
        // 0/0 的 usage 视为无用量，不产生事件。
        assert_eq!(
            parse_sse_line(r#"data: {"usage":{"prompt_tokens":0,"completion_tokens":0}}"#),
            vec![]
        );
    }

    #[test]
    fn validate_messages_rejects_bad_input() {
        assert!(validate_messages(&[]).is_err());
        assert!(validate_messages(&[ChatMessage {
            role: "tool".into(),
            content: "x".into()
        }])
        .is_err());
        assert!(validate_messages(&[ChatMessage {
            role: "user".into(),
            content: "   ".into()
        }])
        .is_err());
        assert!(validate_messages(&[ChatMessage {
            role: "user".into(),
            content: "x".repeat(MAX_INPUT_CHARS + 1)
        }])
        .is_err());
        assert!(validate_messages(&[ChatMessage {
            role: "user".into(),
            content: "hello".into()
        }])
        .is_ok());
    }

    #[test]
    fn http_error_message_maps_common_statuses() {
        assert!(http_error_message(401, r#"{"error":{"message":"bad key"}}"#)
            .contains("API Key 无效"));
        assert!(http_error_message(429, r#"{"error":{"message":"quota"}}"#).contains("限流"));
        assert!(http_error_message(500, "oops").contains("500"));
        assert!(http_error_message(502, "").contains("响应为空"));
    }
}
