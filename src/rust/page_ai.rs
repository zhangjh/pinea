//! 页面深度理解后端（P1-3，design.md §9.3-2）。
//!
//! - 正文提取：调用标签页注入脚本 `__qz.aiExtract()`，返回带段落编号 `[pN]`
//!   的块列表，供问答/翻译/总结把答案引用定位回原文段落。
//! - 表格提取：`__qz.aiTables()` 读取可见表格，返回结构化行数据 + CSV 导出。
//! - 引用定位：`__qz.aiReveal(pN)` 滚动到段落并短暂高亮。
//! - 划词快捷动作：页面气泡经 `pinea-bridge://ai` 回传（每 webview 随机 token
//!   校验、仅活动标签、受页面上下文开关约束），转成 `ai-action` 事件交给外壳 UI。
//! - 布局：右侧 AI 面板打开时在 `Core::ai_panel_w` 预留宽度，页面 webview 让位。

use crate::ai::AiConfig;
use crate::browser;
use crate::db::now_ms;
use crate::shell::Shell;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 单次问答附带正文的字符预算：控制 BYOK 调用成本，超出部分截断并明确标注。
pub const MAX_CONTEXT_CHARS: usize = 32_000;
pub const MAX_SELECTION_CHARS: usize = 6_000;
const MAX_BLOCKS: usize = 600;
const MAX_TABLES: usize = 12;
const MAX_TABLE_ROWS: usize = 300;
const MAX_TABLE_COLS: usize = 40;
const MAX_TABLE_CELL_CHARS: usize = 500;
const EVAL_TIMEOUT: Duration = Duration::from_millis(2500);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PageBlock {
    pub id: String,
    pub kind: String,
    pub text: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PageContext {
    pub tab_id: String,
    pub url: String,
    pub title: String,
    pub lang: String,
    pub blocks: Vec<PageBlock>,
    pub selection: String,
    pub chars: usize,
    pub truncated: bool,
}

#[derive(Deserialize, Debug, Default)]
struct RawExtract {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    lang: String,
    #[serde(default)]
    blocks: Vec<PageBlock>,
    #[serde(default)]
    selection: String,
    #[serde(default)]
    truncated: bool,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct PageTable {
    pub id: String,
    #[serde(default)]
    pub caption: String,
    pub rows: Vec<Vec<String>>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Deserialize, Default)]
struct BridgeAiMsg {
    #[serde(default)]
    action: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    t: String,
}

pub(crate) fn ensure_context_enabled(shell: &Shell) -> Result<(), String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    if !AiConfig::load(&core.db).context_enabled {
        return Err("已在 AI 设置中关闭页面上下文，开启后才能读取当前页。".into());
    }
    Ok(())
}

/// 解析标签页坐标：显式 `tab_id` 或当前活动标签。
pub(crate) fn resolve_tab(shell: &Shell, tab_id: Option<&str>) -> Result<(String, String), String> {
    let st = shell.state();
    let core = st.0.lock().unwrap();
    let id = match tab_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => core
            .active_id()
            .ok_or_else(|| "没有打开的标签页".to_string())?,
    };
    let rt = core
        .tabs
        .get(&id)
        .ok_or_else(|| "标签页不存在或已关闭".to_string())?;
    if rt.state != "live" && rt.state != "warm" {
        return Err("标签页未加载，请先打开该页面".into());
    }
    let label = rt
        .label
        .clone()
        .ok_or_else(|| "标签页尚未加载完成".to_string())?;
    Ok((id, label))
}

/// `evaluate_script_with_callback` 的结果可能被 JSON 序列化两次（脚本返回 JSON
/// 字符串时），统一拆到对象。
fn parse_js_json(raw: &str) -> Result<serde_json::Value, String> {
    let v: serde_json::Value =
        serde_json::from_str(raw.trim()).map_err(|_| "页面脚本返回格式错误".to_string())?;
    match v {
        serde_json::Value::String(inner) => {
            serde_json::from_str(&inner).map_err(|_| "页面脚本返回格式错误".to_string())
        }
        other => Ok(other),
    }
}

pub(crate) fn eval_page_json(shell: &Shell, label: &str, js: &str) -> Result<serde_json::Value, String> {
    let raw = shell
        .eval_sync(label, js, EVAL_TIMEOUT)
        .ok_or_else(|| "读取页面超时：页面无响应或尚未加载完成".to_string())?;
    parse_js_json(&raw)
}

fn is_block_id(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('p') else {
        return false;
    };
    !rest.is_empty() && rest.len() <= 4 && rest.bytes().all(|b| b.is_ascii_digit())
}

fn is_table_id(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('t') else {
        return false;
    };
    !rest.is_empty() && rest.len() <= 3 && rest.bytes().all(|b| b.is_ascii_digit())
}

/// 按字符预算截断段落列表（纯函数，便于单测）。`pre_truncated` 表示页面脚本侧
/// 已因块数/总长截断。
pub fn truncate_blocks(
    raw_blocks: Vec<PageBlock>,
    pre_truncated: bool,
) -> (Vec<PageBlock>, usize, bool) {
    let mut out = Vec::new();
    let mut chars = 0usize;
    let mut truncated = pre_truncated;
    for b in raw_blocks {
        if out.len() >= MAX_BLOCKS {
            truncated = true;
            break;
        }
        let mut text = b.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        let remaining = MAX_CONTEXT_CHARS.saturating_sub(chars);
        if remaining == 0 {
            truncated = true;
            break;
        }
        let len = text.chars().count();
        if len > remaining {
            text = text.chars().take(remaining.saturating_sub(1)).collect::<String>() + "…";
            truncated = true;
        }
        chars += text.chars().count();
        out.push(PageBlock {
            id: b.id,
            kind: b.kind,
            text,
        });
        if chars >= MAX_CONTEXT_CHARS {
            truncated = true;
            break;
        }
    }
    (out, chars, truncated)
}

fn sanitize_table(mut t: PageTable) -> Option<PageTable> {
    if !is_table_id(&t.id) {
        return None;
    }
    t.caption = t.caption.trim().chars().take(200).collect();
    t.rows.truncate(MAX_TABLE_ROWS);
    for row in &mut t.rows {
        row.truncate(MAX_TABLE_COLS);
        for cell in row.iter_mut() {
            if cell.chars().count() > MAX_TABLE_CELL_CHARS {
                *cell = cell.chars().take(MAX_TABLE_CELL_CHARS).collect::<String>() + "…";
            }
        }
    }
    t.rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    if t.rows.is_empty() {
        return None;
    }
    Some(t)
}

/// 读取当前（或指定）标签页正文并截断到预算内。
pub fn extract(shell: &Shell, tab_id: Option<String>) -> Result<PageContext, String> {
    ensure_context_enabled(shell)?;
    let (id, label) = resolve_tab(shell, tab_id.as_deref())?;
    let js = "window.__qz && window.__qz.aiExtract ? window.__qz.aiExtract() : JSON.stringify({error:'页面脚本未注入，请刷新页面后重试'})";
    let v = eval_page_json(shell, &label, js)?;
    let raw: RawExtract =
        serde_json::from_value(v).map_err(|e| format!("解析页面内容失败：{e}"))?;
    if let Some(err) = raw.error {
        let err: String = err.chars().take(200).collect();
        return Err(format!("读取页面内容失败：{err}"));
    }
    let (blocks, chars, truncated) = truncate_blocks(raw.blocks, raw.truncated);
    Ok(PageContext {
        tab_id: id,
        url: raw.url.chars().take(2048).collect(),
        title: raw.title.chars().take(300).collect(),
        lang: raw.lang.chars().take(32).collect(),
        blocks,
        selection: raw.selection.chars().take(MAX_SELECTION_CHARS).collect(),
        chars,
        truncated,
    })
}

/// 提取页面中的可见表格（最多 12 个，行列有上限）。
pub fn tables(shell: &Shell, tab_id: Option<String>) -> Result<Vec<PageTable>, String> {
    ensure_context_enabled(shell)?;
    let (_id, label) = resolve_tab(shell, tab_id.as_deref())?;
    let js = "window.__qz && window.__qz.aiTables ? window.__qz.aiTables() : JSON.stringify({error:'页面脚本未注入，请刷新页面后重试'})";
    let v = eval_page_json(shell, &label, js)?;
    if let Some(err) = v.get("error").and_then(|x| x.as_str()) {
        let err: String = err.chars().take(200).collect();
        return Err(format!("读取表格失败：{err}"));
    }
    let mut out = Vec::new();
    if let Some(arr) = v.get("tables").and_then(|x| x.as_array()) {
        for item in arr {
            if out.len() >= MAX_TABLES {
                break;
            }
            if let Ok(t) = serde_json::from_value::<PageTable>(item.clone()) {
                if let Some(t) = sanitize_table(t) {
                    out.push(t);
                }
            }
        }
    }
    Ok(out)
}

/// 定位到某段落并短暂高亮（JS 端基于最近一次提取的 `q._aiEls`）。
pub fn reveal(shell: &Shell, tab_id: Option<String>, block_id: String) -> Result<(), String> {
    let bid = block_id.trim();
    if !is_block_id(bid) {
        return Err("无效的段落编号".into());
    }
    let (id, _label) = resolve_tab(shell, tab_id.as_deref())?;
    let arg = serde_json::to_string(bid).map_err(|e| e.to_string())?;
    let js = format!("window.__qz && window.__qz.aiReveal && window.__qz.aiReveal({arg})");
    browser::eval_in_tab(shell, &id, &js);
    Ok(())
}

fn csv_escape(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

/// 表格转 CSV（纯函数，便于单测）。
pub fn table_csv(t: &PageTable) -> String {
    t.rows
        .iter()
        .map(|r| r.iter().map(|c| csv_escape(c)).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join("\r\n")
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn file_stamp() -> String {
    let secs = now_ms() / 1000;
    let (y, m, d) = civil_from_days(secs / 86_400);
    let rem = secs % 86_400;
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

/// 把指定表格导出为 CSV（UTF-8 BOM，Excel 可直接打开）到下载目录。
pub fn export_table(
    shell: &Shell,
    tab_id: Option<String>,
    table_id: String,
) -> Result<String, String> {
    let tid = table_id.trim().to_string();
    if !is_table_id(&tid) {
        return Err("无效的表格编号".into());
    }
    let list = tables(shell, tab_id)?;
    let t = list
        .into_iter()
        .find(|t| t.id == tid)
        .ok_or_else(|| "表格不存在或页面已变化，请重新提取".to_string())?;
    let csv = format!("\u{feff}{}", table_csv(&t));
    let dir = browser::downloads_dir(shell);
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建下载目录：{e}"))?;
    let stamp = file_stamp();
    let mut path = dir.join(format!("pinea-table-{stamp}.csv"));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("pinea-table-{stamp}-{n}.csv"));
        n += 1;
    }
    std::fs::write(&path, csv).map_err(|e| format!("写入 CSV 失败：{e}"))?;
    Ok(path.to_string_lossy().to_string())
}

/// 右侧 AI 面板开关与拖动宽度：在布局里为面板预留宽度并立即重排页面 webview。
pub fn set_panel(shell: &Shell, open: bool, width: Option<f64>) {
    {
        let st = shell.state();
        let mut core = st.0.lock().unwrap();
        if let Some(w) = width.filter(|_| open) {
            core.ai_panel_base_w = w.clamp(browser::AI_PANEL_W_MIN, browser::AI_PANEL_W_MAX);
        }
        core.ai_panel_w = if open {
            core.ai_panel_base_w * core.ui_zoom
        } else {
            0.0
        };
    }
    browser::apply_layout(shell);
}

/// `pinea-bridge://ai?d={"action","text","t"}`：划词快捷动作。
///
/// 安全门：token 必须匹配该标签页注入脚本里的随机值（页面脚本无法读取闭包内的
/// token，无法伪造触发），且只有当前活动标签的动作才会生效；上下文开关关闭时
/// 只提示不转发。
pub fn handle_bridge(shell: &Shell, tab_id: &str, u: &url::Url) {
    let raw = u
        .query_pairs()
        .find(|(k, _)| k == "d")
        .map(|(_, v)| v.to_string())
        .unwrap_or_default();
    let Ok(msg) = serde_json::from_str::<BridgeAiMsg>(&raw) else {
        return;
    };
    if !matches!(msg.action.as_str(), "explain" | "translate" | "summarize" | "extract") {
        return;
    }
    let text: String = msg.text.trim().chars().take(MAX_SELECTION_CHARS).collect();
    if text.is_empty() {
        return;
    }
    let ok = {
        let st = shell.state();
        let core = st.0.lock().unwrap();
        if core.active_id().as_deref() != Some(tab_id) {
            false
        } else {
            let tok = core
                .tabs
                .get(tab_id)
                .and_then(|r| r.key_token.clone())
                .unwrap_or_default();
            !tok.is_empty() && msg.t == tok
        }
    };
    if !ok {
        return;
    }
    if let Err(e) = ensure_context_enabled(shell) {
        browser::emit_toast(shell, "info", "页面上下文已关闭", &e);
        return;
    }
    let _ = shell.emit(
        "ai-action",
        serde_json::json!({ "action": msg.action, "text": text, "tabId": tab_id }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blk(id: &str, text: &str) -> PageBlock {
        PageBlock {
            id: id.into(),
            kind: "p".into(),
            text: text.into(),
        }
    }

    #[test]
    fn truncate_blocks_respects_char_budget() {
        let blocks = vec![
            blk("p1", &"a".repeat(20_000)),
            blk("p2", &"b".repeat(20_000)),
        ];
        let (out, chars, truncated) = truncate_blocks(blocks, false);
        assert_eq!(out.len(), 2);
        assert!(truncated);
        assert_eq!(chars, MAX_CONTEXT_CHARS);
        assert!(out[1].text.ends_with('…'));
        // 第一块完整保留，第二块截到预算剩余。
        assert_eq!(out[0].text.chars().count(), 20_000);

        let (out, chars, truncated) = truncate_blocks(vec![blk("p1", "short")], false);
        assert_eq!(out.len(), 1);
        assert_eq!(chars, 5);
        assert!(!truncated);

        // JS 侧已截断时标记透传。
        let (_, _, truncated) = truncate_blocks(vec![blk("p1", "x")], true);
        assert!(truncated);

        // 空块跳过。
        let (out, chars, _) = truncate_blocks(vec![blk("p1", "  "), blk("p2", "ok")], false);
        assert_eq!(out.len(), 1);
        assert_eq!(chars, 2);
    }

    #[test]
    fn table_csv_escapes_and_exports_rows() {
        let t = PageTable {
            id: "t1".into(),
            caption: "价格表".into(),
            rows: vec![
                vec!["名称".into(), "价格".into()],
                vec!["A, inc".into(), "12\"3".into()],
                vec!["多行\n文本".into(), "".into()],
            ],
            truncated: false,
        };
        assert_eq!(
            table_csv(&t),
            "名称,价格\r\n\"A, inc\",\"12\"\"3\"\r\n\"多行\n文本\","
        );
    }

    #[test]
    fn sanitize_table_limits_and_filters() {
        let mut rows = vec![vec!["a".into(), "b".into()]];
        for i in 0..(MAX_TABLE_ROWS + 10) {
            rows.push(vec![format!("r{i}"), "x".into()]);
        }
        let t = sanitize_table(PageTable {
            id: "t2".into(),
            caption: "  cap  ".into(),
            rows,
            truncated: false,
        })
        .unwrap();
        assert_eq!(t.rows.len(), MAX_TABLE_ROWS);
        assert_eq!(t.caption, "cap");

        assert!(sanitize_table(PageTable {
            id: "bad".into(),
            caption: String::new(),
            rows: vec![vec!["x".into()]],
            truncated: false,
        })
        .is_none());
        assert!(sanitize_table(PageTable {
            id: "t1".into(),
            caption: String::new(),
            rows: vec![vec!["  ".into()]],
            truncated: false,
        })
        .is_none());
    }

    #[test]
    fn id_validation() {
        assert!(is_block_id("p1"));
        assert!(is_block_id("p120"));
        assert!(!is_block_id("p"));
        assert!(!is_block_id("t1"));
        assert!(!is_block_id("p1; alert(1)"));
        assert!(is_table_id("t12"));
        assert!(!is_table_id("t"));
        assert!(!is_table_id("p1"));
    }

    #[test]
    fn parse_js_json_unwraps_double_serialized_string() {
        let raw = "\"{\\\"title\\\":\\\"t\\\"}\"";
        let v = parse_js_json(raw).unwrap();
        assert_eq!(v["title"], "t");
        let v = parse_js_json("{\"a\":1}").unwrap();
        assert_eq!(v["a"], 1);
        assert!(parse_js_json("not json").is_err());
    }

    #[test]
    fn bridge_message_rejects_unknown_actions() {
        let msg: BridgeAiMsg =
            serde_json::from_str(r#"{"action":"explain","text":"hi","t":"x"}"#).unwrap();
        assert_eq!(msg.action, "explain");
        assert_eq!(msg.text, "hi");
        let msg: BridgeAiMsg = serde_json::from_str(r#"{"action":"delete","text":"hi"}"#).unwrap();
        assert!(!matches!(msg.action.as_str(), "explain" | "translate" | "summarize" | "extract"));
    }

    #[test]
    fn file_stamp_shape() {
        let s = file_stamp();
        assert_eq!(s.len(), 15);
        assert_eq!(s.as_bytes()[8], b'-');
    }
}
