//! AI 接入通道（P1-1 最小闭环，design.md §9.1）。
//!
//! - BYOK：Base URL 可配，按地址自动选择协议：
//!   - OpenAI 兼容接口（`/chat/completions`，`Authorization: Bearer`）；
//!   - Gemini 原生 Interactions API（`/interactions`，`x-goog-api-key`，
//!     step 事件流）。`.../v1beta/openai` 仍走 OpenAI 兼容通道。
//!   API Key 经 `secret.rs` 存系统钥匙串（macOS）或 DPAPI 密文（Windows），
//!   不进 SQLite 明文、同步与日志。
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
use std::collections::HashMap;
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
    /// 页面上下文开关（P1-3）：关闭后不读取当前页正文/选中文本，划词动作也不可用。
    pub context_enabled: bool,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct AiConfigPatch {
    pub enabled: Option<bool>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub context_enabled: Option<bool>,
}

impl AiConfig {
    pub fn load(db: &Connection) -> AiConfig {
        AiConfig {
            enabled: get_setting(db, "ai_enabled")
                .map(|v| v == "1")
                .unwrap_or(false),
            base_url: get_setting(db, "ai_base_url")
                .map(|v| v.trim().trim_end_matches('/').to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_BASE_URL.to_string()),
            model: get_setting(db, "ai_model")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_MODEL.to_string()),
            context_enabled: get_setting(db, "ai_context_enabled")
                .map(|v| v != "0")
                .unwrap_or(true),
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
        let context_enabled = patch.context_enabled.unwrap_or(cur.context_enabled);
        set_setting(db, "ai_enabled", if enabled { "1" } else { "0" })?;
        set_setting(db, "ai_base_url", &base_url)?;
        set_setting(db, "ai_model", &model)?;
        set_setting(
            db,
            "ai_context_enabled",
            if context_enabled { "1" } else { "0" },
        )?;
        Ok(AiConfig {
            enabled,
            base_url,
            model,
            context_enabled,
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
    pub context_enabled: bool,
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

fn build_status(db: &Connection, cfg: &AiConfig, key: Option<&str>, key_error: &str) -> AiStatus {
    let sum = usage_summary(db);
    AiStatus {
        enabled: cfg.enabled,
        context_enabled: cfg.context_enabled,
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

/// 测试连接的临时表单值：只用于本次请求，不写 settings、不保存 Key。
/// 未传或为空的字段回退到已保存配置（Key 未传时回退到系统密钥存储）。
#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TestConnection {
    pub key: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
}

/// 接口协议：OpenAI 兼容 Chat Completions，或 Gemini 原生 Interactions API。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    OpenAi,
    Gemini,
}

/// 根据 Base URL 判定协议：
/// - 路径以 `/interactions` 结尾，或主机为 Gemini 官方域名且路径不含 `/openai`
///   → Gemini 原生（`.../v1beta`、`.../v1beta/interactions` 均可直接填）；
/// - 其余按 OpenAI 兼容处理（含 `.../v1beta/openai`、`.../chat/completions`）。
pub fn protocol_for(base_url: &str) -> Protocol {
    let b = base_url.trim().trim_end_matches('/');
    let lower = b.to_ascii_lowercase();
    if lower.ends_with("/interactions") {
        return Protocol::Gemini;
    }
    if lower.ends_with("/openai") || lower.contains("/openai/") {
        return Protocol::OpenAi;
    }
    let gemini_host = url::Url::parse(b)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .map(|h| h == "generativelanguage.googleapis.com" || h == "aiplatform.googleapis.com")
        .unwrap_or(false);
    if gemini_host {
        Protocol::Gemini
    } else {
        Protocol::OpenAi
    }
}

/// 把配置的 Base URL 规范成实际请求端点：
/// - OpenAI 兼容：补 `/chat/completions`（已带完整路径时原样使用）；
/// - Gemini 原生：补 `/interactions`；裸域名（无路径）补 `/v1beta/interactions`。
pub fn endpoint(base_url: &str) -> String {
    let b = base_url.trim().trim_end_matches('/');
    if protocol_for(b) == Protocol::Gemini {
        if b.to_ascii_lowercase().ends_with("/interactions") {
            return b.to_string();
        }
        let empty_path = url::Url::parse(b)
            .ok()
            .map(|u| u.path().trim_matches('/').is_empty())
            .unwrap_or(false);
        return if empty_path {
            format!("{b}/v1beta/interactions")
        } else {
            format!("{b}/interactions")
        };
    }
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

/// Gemini Interactions API 请求体：`system` 消息合并进 `system_instruction`，
/// 其余消息映射为无状态 `input` 历史（`user_input` / `model_output`）。
/// 固定 `store: false`：不把页面正文与对话留在服务商侧（对应隐私承诺）。
pub fn gemini_request_body(model: &str, messages: &[ChatMessage]) -> serde_json::Value {
    let mut system: Vec<&str> = Vec::new();
    let mut input: Vec<serde_json::Value> = Vec::new();
    for m in messages {
        match m.role.as_str() {
            "system" => system.push(m.content.as_str()),
            "assistant" => input.push(serde_json::json!({
                "type": "model_output",
                "content": [{ "type": "text", "text": m.content }]
            })),
            _ => input.push(serde_json::json!({
                "type": "user_input",
                "content": [{ "type": "text", "text": m.content }]
            })),
        }
    }
    let mut body = serde_json::json!({
        "model": model,
        "input": input,
        "stream": true,
        "store": false,
    });
    if !system.is_empty() {
        body["system_instruction"] = serde_json::Value::String(system.join("\n\n"));
    }
    body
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
        out.push(SseEvent::Error(error_text_from_value(err)));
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
        let c = u
            .get("completion_tokens")
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        if p > 0 || c > 0 {
            out.push(SseEvent::Usage {
                prompt_tokens: p,
                completion_tokens: c,
            });
        }
    }
    out
}

fn error_text_from_value(err: &serde_json::Value) -> String {
    err.get("message")
        .and_then(|m| m.as_str())
        .map(|s| s.to_string())
        .or_else(|| err.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| err.to_string())
}

/// 解析 Gemini Interactions API 的一行 SSE。
/// 流按 step 组织：`step.start` 标记该 index 的 step 类型，`step.delta` 携带
/// 增量；只采纳 `model_output` step 的 `text` 增量（thought / thought_signature
/// 丢弃）。`interaction.completed` 的 usage 取 `total_input_tokens` 与
/// `total_output_tokens`（`total_thought_tokens` 单列，不并入输出，保持服务端
/// 上报口径）；`[DONE]` 结束。`event:` 行本身忽略，一切以数据里的
/// `event_type` 为准。
pub fn parse_gemini_sse_line(line: &str, step_types: &mut HashMap<i64, String>) -> Vec<SseEvent> {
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
        out.push(SseEvent::Error(error_text_from_value(err)));
        return out;
    }
    let event = v.get("event_type").and_then(|x| x.as_str()).unwrap_or("");
    let index = v.get("index").and_then(|x| x.as_i64());
    match event {
        "step.start" => {
            if let (Some(i), Some(kind)) = (
                index,
                v.get("step")
                    .and_then(|s| s.get("type"))
                    .and_then(|t| t.as_str()),
            ) {
                step_types.insert(i, kind.to_string());
            }
        }
        "step.stop" => {
            if let Some(i) = index {
                step_types.remove(&i);
            }
        }
        "step.delta" => {
            let Some(delta) = v.get("delta") else {
                return out;
            };
            if delta.get("type").and_then(|x| x.as_str()) != Some("text") {
                return out;
            }
            if let Some(kind) = index.and_then(|i| step_types.get(&i)) {
                if kind != "model_output" {
                    return out;
                }
            }
            if let Some(text) = delta.get("text").and_then(|x| x.as_str()) {
                if !text.is_empty() {
                    out.push(SseEvent::Delta(text.to_string()));
                }
            }
        }
        "interaction.completed" => {
            if let Some(u) = v.get("interaction").and_then(|i| i.get("usage")) {
                let p = u
                    .get("total_input_tokens")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0);
                let c = u
                    .get("total_output_tokens")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0);
                if p > 0 || c > 0 {
                    out.push(SseEvent::Usage {
                        prompt_tokens: p,
                        completion_tokens: c,
                    });
                }
            }
        }
        "interaction.failed" | "error" => {
            let msg = v
                .get("interaction")
                .and_then(|i| i.get("error"))
                .map(error_text_from_value)
                .unwrap_or_else(|| "Gemini 返回失败状态".to_string());
            out.push(SseEvent::Error(msg));
        }
        _ => {}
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
    // Google API 的出错响应有时是数组包裹：[{ "error": { ... } }]。
    let root = match v.as_array() {
        Some(items) => items
            .iter()
            .find(|x| x.get("error").is_some_and(|e| !e.is_null()))?,
        None => &v,
    };
    let e = root.get("error").filter(|e| !e.is_null())?;
    Some(error_text_from_value(e))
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
        400 if detail.to_ascii_lowercase().contains("api key") => {
            format!("API Key 无效或已过期（400）：{detail}")
        }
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

struct StreamOutcome {
    text: String,
    usage: Option<(i64, i64)>,
}

/// 传输层瞬时故障判定：连接被重置/中断/超时。HTTP 状态错误（401/429 等）
/// 与模型返回的业务错误不重试，避免把无效 Key、限流当成网络抖动反复打。
fn is_transient_transport(msg: &str) -> bool {
    msg.starts_with("请求失败") || msg.starts_with("读取流式响应中断")
}

/// 发送流式请求并逐行解析 SSE。HTTP 层与协议层解耦：`parse_line` 决定如何把
/// 一行 SSE 变成事件（OpenAI 兼容 / Gemini 原生），`on_delta` 负责增量展示。
fn post_stream(
    url: &str,
    auth_name: &str,
    auth_value: &str,
    body_str: &str,
    mut parse_line: impl FnMut(&str) -> Vec<SseEvent>,
    mut on_delta: impl FnMut(&str),
) -> Result<StreamOutcome, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(300)))
        .http_status_as_error(false)
        .build()
        .into();

    let mut resp = agent
        .post(url)
        .header(auth_name, auth_value)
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
    let mut usage: Option<(i64, i64)> = None;
    loop {
        line.clear();
        let n = match reader.read_line(&mut line) {
            Ok(n) => n,
            Err(e) => return Err(format!("读取流式响应中断：{e}")),
        };
        if n == 0 {
            break;
        }
        for ev in parse_line(&line) {
            match ev {
                SseEvent::Delta(d) => {
                    text.push_str(&d);
                    on_delta(&d);
                }
                SseEvent::Usage {
                    prompt_tokens,
                    completion_tokens,
                } => usage = Some((prompt_tokens, completion_tokens)),
                SseEvent::Error(msg) => return Err(format!("模型返回错误：{msg}")),
                SseEvent::Done => return Ok(StreamOutcome { text, usage }),
            }
        }
    }
    Ok(StreamOutcome { text, usage })
}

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
    stream_chat(
        shell,
        stream_id,
        &messages,
        &feature,
        &cfg.base_url,
        &cfg.model,
        &key,
    )
}

/// 测试连接：用表单当前值发一条测试消息并记用量，但**不保存**任何设置或 Key。
/// 测试是显式动作，不要求「启用 AI 助手」已保存为开启。
pub fn test_connection(
    shell: &Shell,
    stream_id: &str,
    over: TestConnection,
) -> Result<ChatDone, String> {
    let (cfg, stored_key) = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        let cfg = AiConfig::load(&core.db);
        let key = secret::get_secret(&core.db, SECRET_NAME)?;
        (cfg, key)
    };
    let given_key = over
        .key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_string);
    let key = match given_key {
        Some(k) => k,
        None => stored_key
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| "尚未配置 API Key，请先在设置中填写".to_string())?,
    };
    let base_url = match over.base_url.as_deref() {
        Some(v) => normalize_base_url(v)?,
        None => cfg.base_url,
    };
    let model = match over.model.as_deref() {
        Some(v) => normalize_model(v)?,
        None => cfg.model,
    };
    let messages = vec![ChatMessage {
        role: "user".into(),
        content: "请用一句话回复「连接正常」。".into(),
    }];
    stream_chat(shell, stream_id, &messages, "test", &base_url, &model, &key)
}

/// 按给定配置发起一次流式对话并记账：`chat` 与 `test_connection` 共用。
fn stream_chat(
    shell: &Shell,
    stream_id: &str,
    messages: &[ChatMessage],
    feature: &str,
    base_url: &str,
    model: &str,
    key: &str,
) -> Result<ChatDone, String> {
    validate_messages(messages)?;

    let proto = protocol_for(base_url);
    let url = endpoint(base_url);
    let (body, auth_name, auth_value) = match proto {
        Protocol::OpenAi => (
            request_body(model, messages),
            "Authorization",
            format!("Bearer {key}"),
        ),
        Protocol::Gemini => (
            gemini_request_body(model, messages),
            "x-goog-api-key",
            key.to_string(),
        ),
    };
    let body_str = serde_json::to_string(&body).map_err(|e| e.to_string())?;

    // 连接被重置（如 Windows 10054、代理断开空闲连接）属于瞬时故障：还没有
    // 任何增量下发时重试两次，避免把一次网络抖动直接抛给对话/任务代理。
    // 一旦已有增量输出就不再重试，避免重复内容与重复计费。
    let mut streamed = false;
    let mut attempt = 0u32;
    let outcome = loop {
        attempt += 1;
        let mut pending = String::new();
        let mut last_flush = Instant::now();
        let mut gemini_steps: HashMap<i64, String> = HashMap::new();
        let res = post_stream(
            &url,
            auth_name,
            &auth_value,
            &body_str,
            |line| match proto {
                Protocol::OpenAi => parse_sse_line(line),
                Protocol::Gemini => parse_gemini_sse_line(line, &mut gemini_steps),
            },
            |d| {
                pending.push_str(d);
                if pending.len() >= 32 || last_flush.elapsed() >= Duration::from_millis(80) {
                    streamed = true;
                    emit_delta(shell, stream_id, &mut pending);
                    last_flush = Instant::now();
                }
            },
        );
        if !pending.is_empty() {
            streamed = true;
            emit_delta(shell, stream_id, &mut pending);
        }
        match res {
            Ok(o) => break o,
            Err(e) if attempt < 3 && !streamed && is_transient_transport(&e) => {
                eprintln!("pinea: ai transport retry {attempt}: {e}");
                std::thread::sleep(Duration::from_millis(300 * u64::from(attempt)));
            }
            Err(e) => return Err(e),
        }
    };

    // 只认服务端 usage；未上报时记 0，不做字符估算。
    let (prompt_tokens, completion_tokens) = outcome.usage.unwrap_or((0, 0));
    let text = outcome.text;
    {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if let Err(e) = record_usage(
            &core.db,
            model,
            prompt_tokens,
            completion_tokens,
            BillingSource::Byok,
            feature,
        ) {
            eprintln!("pinea: ai usage record failed: {e}");
        }
    }
    Ok(ChatDone {
        ok: true,
        text,
        prompt_tokens,
        completion_tokens,
        model: model.to_string(),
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
            context_enabled: true,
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
        assert!(s.context_enabled);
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
        assert!(cur.context_enabled);

        let cfg = AiConfig::save(
            &db,
            &AiConfigPatch {
                enabled: Some(true),
                base_url: Some("https://api.deepseek.com/v1/".into()),
                model: Some(" deepseek-chat ".into()),
                context_enabled: Some(false),
            },
        )
        .unwrap();
        assert!(cfg.enabled);
        assert!(!cfg.context_enabled);
        assert_eq!(cfg.base_url, "https://api.deepseek.com/v1");
        assert_eq!(cfg.model, "deepseek-chat");

        let reloaded = AiConfig::load(&db);
        assert_eq!(reloaded.base_url, "https://api.deepseek.com/v1");
        assert_eq!(reloaded.model, "deepseek-chat");
        assert!(!reloaded.context_enabled);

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
        assert!(!cfg.context_enabled);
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
            parse_sse_line(
                r#"data: {"choices":[{"delta":{"content":null},"finish_reason":"stop"}]}"#
            ),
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
    fn transient_transport_detection_skips_business_errors() {
        assert!(is_transient_transport(
            "请求失败：io: 远程主机强迫关闭了一个现有的连接。 (os error 10054)"
        ));
        assert!(is_transient_transport("读取流式响应中断：connection reset"));
        assert!(!is_transient_transport("模型返回错误：invalid request"));
        assert!(!is_transient_transport(
            "API Key 无效或已过期（401）：bad key"
        ));
        assert!(!is_transient_transport(
            "请求被限流或额度不足（429）：quota"
        ));
    }

    #[test]
    fn http_error_message_maps_common_statuses() {
        assert!(
            http_error_message(401, r#"{"error":{"message":"bad key"}}"#).contains("API Key 无效")
        );
        assert!(http_error_message(429, r#"{"error":{"message":"quota"}}"#).contains("限流"));
        assert!(http_error_message(500, "oops").contains("500"));
        assert!(http_error_message(502, "").contains("响应为空"));
        // Google 的 JSON 数组错误体：解出 message 而不再把原始 JSON 前缀甩到界面。
        let google = r#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}]"#;
        let msg = http_error_message(400, google);
        assert!(msg.starts_with("API Key 无效或已过期（400）："));
        assert!(msg.contains("API key not valid"));
        assert!(!msg.contains("\"code\""));
    }

    #[test]
    fn gemini_endpoint_and_protocol_detection() {
        use Protocol::{Gemini, OpenAi};
        assert_eq!(protocol_for("https://api.openai.com/v1"), OpenAi);
        assert_eq!(protocol_for("https://api.deepseek.com/v1"), OpenAi);
        assert_eq!(
            protocol_for("https://generativelanguage.googleapis.com/v1beta/openai"),
            OpenAi
        );
        assert_eq!(
            endpoint("https://generativelanguage.googleapis.com/v1beta/openai"),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert_eq!(
            protocol_for("https://generativelanguage.googleapis.com/v1beta/interactions"),
            Gemini
        );
        assert_eq!(
            endpoint("https://generativelanguage.googleapis.com/v1beta/interactions"),
            "https://generativelanguage.googleapis.com/v1beta/interactions"
        );
        assert_eq!(
            endpoint("https://generativelanguage.googleapis.com/v1beta"),
            "https://generativelanguage.googleapis.com/v1beta/interactions"
        );
        assert_eq!(
            endpoint("https://generativelanguage.googleapis.com"),
            "https://generativelanguage.googleapis.com/v1beta/interactions"
        );
        assert_eq!(
            protocol_for("https://generativelanguage.googleapis.com/v1beta"),
            Gemini
        );
        // 自定义网关只要路径以 /interactions 结尾即走 Gemini 原生协议。
        assert_eq!(
            protocol_for("https://gw.example.com/api/google/v1beta/interactions"),
            Gemini
        );
        assert_eq!(
            endpoint("https://gw.example.com/api/google/v1beta/interactions"),
            "https://gw.example.com/api/google/v1beta/interactions"
        );
        assert_eq!(protocol_for("https://gw.example.com/v1"), OpenAi);
    }

    #[test]
    fn gemini_request_body_maps_messages() {
        let msgs = vec![
            ChatMessage {
                role: "system".into(),
                content: "规则一".into(),
            },
            ChatMessage {
                role: "system".into(),
                content: "规则二".into(),
            },
            ChatMessage {
                role: "user".into(),
                content: "问一".into(),
            },
            ChatMessage {
                role: "assistant".into(),
                content: "答一".into(),
            },
            ChatMessage {
                role: "user".into(),
                content: "问二".into(),
            },
        ];
        let body = gemini_request_body("gemini-helium", &msgs);
        assert_eq!(body["model"], "gemini-helium");
        assert_eq!(body["stream"], true);
        assert_eq!(body["store"], false);
        assert_eq!(body["system_instruction"], "规则一\n\n规则二");
        let input = body["input"].as_array().unwrap();
        assert_eq!(input.len(), 3);
        assert_eq!(input[0]["type"], "user_input");
        assert_eq!(input[0]["content"][0]["type"], "text");
        assert_eq!(input[0]["content"][0]["text"], "问一");
        assert_eq!(input[1]["type"], "model_output");
        assert_eq!(input[1]["content"][0]["text"], "答一");
        assert_eq!(input[2]["type"], "user_input");
        assert_eq!(input[2]["content"][0]["text"], "问二");

        let single = gemini_request_body(
            "gemini-helium",
            &[ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            }],
        );
        assert!(single.get("system_instruction").is_none());
    }

    #[test]
    fn gemini_sse_parser_handles_steps_thought_and_usage() {
        let mut steps: HashMap<i64, String> = HashMap::new();
        assert_eq!(
            parse_gemini_sse_line("event: step.start", &mut steps),
            vec![]
        );
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"interaction":{"id":"v1_1","status":"in_progress"},"event_type":"interaction.created"}"#,
                &mut steps
            ),
            vec![]
        );
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"index":0,"step":{"type":"thought"},"event_type":"step.start"}"#,
                &mut steps
            ),
            vec![]
        );
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"index":0,"delta":{"signature":"sig","type":"thought_signature"},"event_type":"step.delta"}"#,
                &mut steps
            ),
            vec![]
        );
        // 思考 step 即使带 text 也不输出。
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"index":0,"delta":{"text":"内部推理","type":"text"},"event_type":"step.delta"}"#,
                &mut steps
            ),
            vec![]
        );
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"index":1,"step":{"type":"model_output"},"event_type":"step.start"}"#,
                &mut steps
            ),
            vec![]
        );
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"index":1,"delta":{"text":"你好","type":"text"},"event_type":"step.delta"}"#,
                &mut steps
            ),
            vec![SseEvent::Delta("你好".into())]
        );
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"index":1,"delta":{"type":"image"},"event_type":"step.delta"}"#,
                &mut steps
            ),
            vec![]
        );
        assert_eq!(
            parse_gemini_sse_line(r#"data: {"index":1,"event_type":"step.stop"}"#, &mut steps),
            vec![]
        );
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"interaction":{"id":"v1_1","status":"completed","usage":{"total_tokens":346,"total_input_tokens":11,"total_output_tokens":90,"total_thought_tokens":245}},"event_type":"interaction.completed"}"#,
                &mut steps
            ),
            vec![SseEvent::Usage {
                prompt_tokens: 11,
                completion_tokens: 90
            }]
        );
        assert_eq!(
            parse_gemini_sse_line(
                r#"data: {"interaction":{"status":"failed","error":{"message":"blocked"}},"event_type":"interaction.failed"}"#,
                &mut steps
            ),
            vec![SseEvent::Error("blocked".into())]
        );
        assert_eq!(
            parse_gemini_sse_line(r#"data: {"error":{"message":"bad key"}}"#, &mut steps),
            vec![SseEvent::Error("bad key".into())]
        );
        assert_eq!(
            parse_gemini_sse_line("data: [DONE]", &mut steps),
            vec![SseEvent::Done]
        );
    }

    #[test]
    fn post_stream_sends_goog_header_and_parses_gemini_stream() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 1024];
            let mut header_end: Option<usize> = None;
            let mut content_len = 0usize;
            loop {
                let n = sock.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if header_end.is_none() {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let head = String::from_utf8_lossy(&buf[..pos]).to_ascii_lowercase();
                        for line in head.lines() {
                            if let Some(v) = line.strip_prefix("content-length:") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                }
                if let Some(h) = header_end {
                    if buf.len() >= h + content_len {
                        break;
                    }
                }
            }
            let req = String::from_utf8_lossy(&buf).to_string();
            let req_lower = req.to_ascii_lowercase();
            assert!(req.starts_with("POST /v1beta/interactions HTTP/1.1"));
            assert!(req_lower.contains("x-goog-api-key: test-key"));
            assert!(!req_lower.contains("authorization:"));
            assert!(req.contains(r#""store":false"#));
            let sse = concat!(
                "event: step.start\n",
                "data: {\"index\":0,\"step\":{\"type\":\"model_output\"},\"event_type\":\"step.start\"}\n\n",
                "event: step.delta\n",
                "data: {\"index\":0,\"delta\":{\"text\":\"hello \",\"type\":\"text\"},\"event_type\":\"step.delta\"}\n\n",
                "event: step.delta\n",
                "data: {\"index\":0,\"delta\":{\"text\":\"world\",\"type\":\"text\"},\"event_type\":\"step.delta\"}\n\n",
                "event: interaction.completed\n",
                "data: {\"interaction\":{\"status\":\"completed\",\"usage\":{\"total_input_tokens\":7,\"total_output_tokens\":2}},\"event_type\":\"interaction.completed\"}\n\n",
                "event: done\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            sock.write_all(resp.as_bytes()).unwrap();
            sock.flush().unwrap();
        });
        let body = r#"{"model":"gemini-helium","input":[{"type":"user_input","content":[{"type":"text","text":"hi"}]}],"stream":true,"store":false}"#;
        let mut steps: HashMap<i64, String> = HashMap::new();
        let mut deltas: Vec<String> = Vec::new();
        let out = post_stream(
            &format!("http://{addr}/v1beta/interactions"),
            "x-goog-api-key",
            "test-key",
            body,
            |line| parse_gemini_sse_line(line, &mut steps),
            |d| deltas.push(d.to_string()),
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(deltas, vec!["hello ", "world"]);
        assert_eq!(out.text, "hello world");
        assert_eq!(out.usage, Some((7, 2)));
    }
}
