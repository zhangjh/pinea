#!/usr/bin/env python3
"""Page Copilot（P1-3）实机验证：页面提取、段落定位、表格导出、右侧面板布局、
划词桥与成品 UI 全链路（本地 SSE mock，不需要真实 API Key）。

用法：
    cargo build --manifest-path src/Cargo.toml
    python scripts/verify-ai-page.py

做法：
- 本地 HTTP 服务提供测试页 `/page`（含段落、表格、隐藏内容、导航/页脚）；
- 同时作为 OpenAI 兼容 SSE mock（127.0.0.1 随机端口），记录请求体；
- 以隔离数据目录启动 debug 版松针（PINEA_E2E 脚本驱动），验证：
  1. 页面注入脚本 `window.__qz.aiExtract/aiTables/aiReveal` 存在，且页面未出现
     `__PINEA__` / `__TAURI_INTERNALS__` 等壳运行时；
  2. `ai_page_extract` 提取标题/段落（跳过隐藏、导航/页脚），选区进入 `selection`；
  3. `ai_page_tables` 返回表格 t1，`ai_export_table` 写出带 BOM 的 CSV 到下载目录；
  4. `ai_page_reveal` 在页面插入高亮并在 1.6s 后自动移除；
  5. 顶栏按钮打开 AI 对话面板：`set_ai_panel` 驱动页面 webview 宽度收缩 380px，
     关闭后恢复；
  6. 页面（含 Trusted Types 策略与 contenteditable 选区）划词弹出 Shadow DOM
     气泡（解释/翻译/总结/提取），点击「解释」经
     `pinea-bridge://ai` 进入壳：打开面板并发起 sel_explain 流式请求，请求 system
     含页面段落上下文；
  7. 面板内针对当前页提问：ai_chat 请求 system 含「页面标题」「[p2] …」与规则，
     流式回答渲染，引用可点击并回到页面高亮对应段落；
  8. 在 AI 配置浮层把「页面上下文」设为禁止并保存：`ai_status.context_enabled=false`，
     `ai_page_extract` / `ai_page_tables` 被拒（提示先开启），配置落盘；
  9. 进程退出后读 SQLite：`ai_context_enabled=0`、`ai_usage` 2 条（mock 用量）。

macOS 说明：E2E 隔离环境跳过系统钥匙串（与 verify-ai.py 一致），无法保存 Key，
因此划词对话/页面问答/引用定位在 macOS 上不执行；页面提取、表格导出、定位高亮、
面板布局与配置开关仍会验证。流式链路需 Windows 实机或 macOS 手动验证。
"""

import json
import os
import platform
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
IS_WIN = platform.system() == "Windows"
IS_MAC = platform.system() == "Darwin"
BIN = os.path.join(ROOT, "src", "target", "debug", "pinea.exe" if IS_WIN else "pinea")

AI_KEY = "sk-local-page-test-key"
MOCK_CHUNKS = ["自动续费条款见 ", "[p2]", "，违约金为 ", "[p3]", "。"]
MOCK_REPLY = "".join(MOCK_CHUNKS)
USAGE_PROMPT = 120
USAGE_COMPLETION = 30

LONG_TEXT = "补充说明：" + ("本条用于验证长正文上下文提取。" * 18)

PAGE_HTML = (
    """<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<title>服务条款</title>
<style>body{font:16px/1.6 sans-serif;max-width:760px;margin:20px auto;padding:0 20px}
table{border-collapse:collapse}th,td{border:1px solid #ccc;padding:2px 8px}</style>
</head><body>
<nav><a href="#x">导航链接不应进入正文</a></nav>
<main>
  <h1>示例条款</h1>
  <p id="auto">自动续费条款：到期前 24 小时可取消，逾期按原价续费。</p>
  <p id="penalty">违约金为订单金额的 20%。</p>
  <p style="display:none">隐藏段落不应被提取。</p>
  <h2>价格表</h2>
  <table id="t1"><caption>价格表</caption>
    <tr><th>名称</th><th>价格</th></tr>
    <tr><td>基础版</td><td>10</td></tr>
    <tr><td>专业版</td><td>20</td></tr>
  </table>
  <p id="long">__LONG__</p>
</main>
<div id="ce" contenteditable="true">自动续费条款：到期前 24 小时可取消，逾期按原价续费。</div>
<footer>页脚不应进入正文</footer>
<script>window.__pageScriptRan = true;</script>
</body></html>"""
).replace("__LONG__", LONG_TEXT)

REQ_LOG = []


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, *args):
        pass

    def _send(self, code, ctype, payload, headers=None):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(payload)))
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        if self.path.split("?")[0] == "/page":
            # 与 Google AI Studio 一致启用 Trusted Types：页面脚本不得依赖 innerHTML，
            # 否则注入脚本的气泡等功能会静默失效。
            self._send(
                200,
                "text/html; charset=utf-8",
                PAGE_HTML.encode("utf-8"),
                {"Content-Security-Policy": "require-trusted-types-for 'script'"},
            )
            return
        self._send(404, "text/plain; charset=utf-8", b"")

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n)
        try:
            body = json.loads(raw.decode("utf-8"))
        except Exception:
            body = {}
        REQ_LOG.append(
            {
                "path": self.path,
                "auth": self.headers.get("Authorization", ""),
                "model": body.get("model"),
                "stream": body.get("stream"),
                "include_usage": (body.get("stream_options") or {}).get("include_usage"),
                "messages": body.get("messages") or [],
            }
        )
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream; charset=utf-8")
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()
        for part in MOCK_CHUNKS:
            data = json.dumps(
                {"choices": [{"delta": {"content": part}}]}, ensure_ascii=False
            )
            self.wfile.write(f"data: {data}\n\n".encode("utf-8"))
            self.wfile.flush()
            time.sleep(0.1)
        usage = json.dumps(
            {
                "choices": [],
                "usage": {
                    "prompt_tokens": USAGE_PROMPT,
                    "completion_tokens": USAGE_COMPLETION,
                    "total_tokens": USAGE_PROMPT + USAGE_COMPLETION,
                },
            }
        )
        self.wfile.write(f"data: {usage}\n\n".encode("utf-8"))
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()


HL_COUNT_JS = (
    "String(Array.from(document.documentElement.children)"
    ".filter(e=>e.style&&e.style.zIndex==='2147483647').length)"
)


def build_script(port, dl_dir):
    base = f"http://127.0.0.1:{port}/v1"
    page_url = f"http://127.0.0.1:{port}/page"
    dl = dl_dir.replace("\\", "/")
    lines, ev_keys, tv_keys = [], [], []

    def wait(ms):
        lines.append(f"wait {ms}")

    def js(code):
        lines.append("js " + code)

    def pe(code):
        lines.append("pageeval " + code)

    def ev(key, code):
        ev_keys.append(key)
        lines.append("evalq " + code)

    def tv(key, code):
        tv_keys.append(key)
        lines.append("tabeval " + code)

    wait(1500)
    js(
        "window.__R={};window.__CH={};window.__PINEA__.listen('ai-stream',(e)=>{"
        "const p=e.payload||{};window.__R[p.stream_id]=(window.__R[p.stream_id]||'')+p.delta;"
        "window.__CH[p.stream_id]=(window.__CH[p.stream_id]||0)+1;});"
    )
    wait(300)
    js(
        "window.__PINEA__.invoke('ai_status').then(r=>{window.__S0=r})"
        ".catch(e=>{window.__S0={err:String(e)}})"
    )
    wait(800)
    ev(
        "init",
        "({k:(window.__S0||{}).key_configured,e:(window.__S0||{}).enabled,"
        "c:(window.__S0||{}).context_enabled,w:(window.__S0||{}).window_days,"
        "err:(window.__S0||{}).err})",
    )
    js(
        "window.__PINEA__.invoke('ai_save_config',{patch:{enabled:true,"
        f"baseUrl:'{base}',model:'mock-model'}}}})"
        ".then(r=>{window.__S1=r}).catch(e=>{window.__S1={err:String(e)}})"
    )
    wait(800)
    ev(
        "cfg",
        "({e:(window.__S1||{}).enabled,m:(window.__S1||{}).model,"
        "c:(window.__S1||{}).context_enabled,err:(window.__S1||{}).err})",
    )
    if IS_WIN:
        js(
            f"window.__PINEA__.invoke('ai_save_key',{{key:'{AI_KEY}'}})"
            ".then(r=>{window.__S2=r}).catch(e=>{window.__S2={err:String(e)}})"
        )
        wait(800)
        ev(
            "key",
            "({k:(window.__S2||{}).key_configured,b:(window.__S2||{}).key_backend,"
            "err:(window.__S2||{}).err})",
        )
    js(
        "window.__PINEA__.invoke('update_settings',{patch:{"
        f"downloadDir:'{dl}'}}}})"
        ".then(r=>{window.__SD={ok:true}}).catch(e=>{window.__SD={err:String(e)}})"
    )
    wait(800)
    ev("dl", "({ok:(window.__SD||{}).ok,err:(window.__SD||{}).err})")

    lines.append("open " + page_url)
    wait(8000)
    tv(
        "inject",
        "JSON.stringify({qz:typeof window.__qz,"
        "ex:typeof (window.__qz||{}).aiExtract,"
        "tb:typeof (window.__qz||{}).aiTables,"
        "rv:typeof (window.__qz||{}).aiReveal,"
        "pinea:typeof window.__PINEA__,tauri:typeof window.__TAURI_INTERNALS__,"
        "title:document.title,lang:document.documentElement.lang,"
        "w:window.innerWidth,script:window.__pageScriptRan})",
    )

    js(
        "window.__PINEA__.invoke('ai_page_extract')"
        ".then(r=>{window.__S3=r}).catch(e=>{window.__S3={err:String(e)}})"
    )
    wait(1000)
    ev(
        "extract",
        "({title:(window.__S3||{}).title,url:(window.__S3||{}).url,"
        "n:((window.__S3||{}).blocks||[]).length,"
        "b:((window.__S3||{}).blocks||[]).map(x=>x.id+'|'+x.kind+'|'+x.text.slice(0,14)).join(';'),"
        "chars:(window.__S3||{}).chars,tr:(window.__S3||{}).truncated,"
        "sel:(window.__S3||{}).selection,err:(window.__S3||{}).err})",
    )

    pe(
        "(()=>{const el=document.getElementById('penalty');const r=document.createRange();"
        "r.selectNodeContents(el);const s=getSelection();s.removeAllRanges();s.addRange(r);})()"
    )
    wait(400)
    js(
        "window.__PINEA__.invoke('ai_page_extract')"
        ".then(r=>{window.__S3b=r}).catch(e=>{window.__S3b={err:String(e)}})"
    )
    wait(1000)
    ev(
        "extract_sel",
        "({sel:((window.__S3b||{}).selection)||'',err:(window.__S3b||{}).err})",
    )

    js(
        "window.__PINEA__.invoke('ai_page_tables')"
        ".then(r=>{window.__S4=r}).catch(e=>{window.__S4={err:String(e)}})"
    )
    wait(800)
    ev(
        "tables",
        "({t:((window.__S4||{}).tables||[]).map(x=>({id:x.id,c:x.caption,"
        "r:x.rows,t:x.truncated})),err:(window.__S4||{}).err})",
    )

    js(
        "window.__PINEA__.invoke('ai_export_table',{tableId:'t1'})"
        ".then(r=>{window.__S5=r}).catch(e=>{window.__S5={err:String(e)}})"
    )
    wait(900)
    ev("export", "({path:(window.__S5||{}).path,err:(window.__S5||{}).err})")

    js(
        "window.__PINEA__.invoke('ai_page_reveal',{blockId:"
        "((((window.__S3||{}).blocks||[]).filter(b=>b.text.indexOf('自动续费')>=0)[0]||{}).id||'p2')})"
        ".then(r=>{window.__S6={ok:true}}).catch(e=>{window.__S6={err:String(e)}})"
    )
    wait(400)
    ev("reveal", "({ok:(window.__S6||{}).ok,err:(window.__S6||{}).err})")
    tv("hl1", HL_COUNT_JS)
    wait(2100)
    tv("hl0", HL_COUNT_JS)

    js("document.querySelector('#btn-ai-panel').click()")
    wait(1200)
    ev(
        "panel",
        "({open:!document.querySelector('#ai-panel').hidden,"
        "cls:document.body.classList.contains('ai-panel-open'),"
        "page:(document.querySelector('#ai-panel-page')||{}).textContent,"
        "ctx:((document.querySelector('#ai-context')||{}).textContent||'').slice(0,80)})",
    )
    tv("w1", "String(window.innerWidth)")

    # 在 contenteditable（编辑器类元素）里划词，同时页面启用 Trusted Types
    pe(
        "(()=>{const el=document.getElementById('ce');const r=document.createRange();"
        "r.selectNodeContents(el);const s=getSelection();s.removeAllRanges();s.addRange(r);"
        "document.dispatchEvent(new MouseEvent('mouseup',{bubbles:true}));})()"
    )
    wait(500)
    tv(
        "bubble",
        "JSON.stringify((()=>{const h=document.querySelector('[data-qz-ai-sel]');"
        "if(!h||!h.shadowRoot)return {has:false};"
        "return {has:true,labels:Array.from(h.shadowRoot.querySelectorAll('button[data-a]'))"
        ".map(x=>x.getAttribute('data-a')+':'+x.textContent),z:h.style.zIndex};})())",
    )

    if IS_WIN:
        pe(
            "(()=>{const h=document.querySelector('[data-qz-ai-sel]');"
            "if(h&&h.shadowRoot)h.shadowRoot.querySelector('button[data-a=explain]').click();})()"
        )
        wait(500)
        tv("bubble_gone", "String(!!document.querySelector('[data-qz-ai-sel]'))")
        wait(3200)
        ev(
            "explain",
            "({ch:Object.keys(window.__CH||{}).map(k=>window.__CH[k]),"
            "cites:Array.from(document.querySelectorAll('#ai-messages .ai-cite')).map(b=>b.dataset.cite),"
            "user:(()=>{const e=document.querySelector('#ai-messages .ai-msg.user .ai-bubble');"
            "return e?e.innerText.slice(0,90):'';})(),"
            "last:(()=>{const e=document.querySelector('#ai-messages .ai-msg.assistant .ai-bubble');"
            "return e?e.innerText.slice(0,120):'';})(),"
            "ctx:((document.querySelector('#ai-context')||{}).textContent||'').slice(0,50)})",
        )
        js(
            "(()=>{const el=document.querySelector('#ai-input');el.value='续费有什么限制？';"
            "el.dispatchEvent(new Event('input',{bubbles:true}));})()"
        )
        js("document.querySelector('#ai-send').click()")
        wait(3400)
        ev(
            "qa",
            "({ch:Object.keys(window.__CH||{}).map(k=>window.__CH[k]),"
            "cites:Array.from(document.querySelectorAll('#ai-messages .ai-cite')).map(b=>b.dataset.cite),"
            "user:(()=>{const a=document.querySelectorAll('#ai-messages .ai-msg.user .ai-bubble');"
            "const e=a[a.length-1];return e?e.innerText.slice(0,60):'';})(),"
            "last:(()=>{const a=document.querySelectorAll('#ai-messages .ai-msg.assistant .ai-bubble');"
            "const e=a[a.length-1];return e?e.innerText.slice(0,120):'';})(),"
            "ctx:((document.querySelector('#ai-context')||{}).textContent||'').slice(0,50),"
            "page:(document.querySelector('#ai-panel-page')||{}).textContent})",
        )
        js("document.querySelector('#ai-messages .ai-cite[data-cite=p2]').click()")
        wait(250)
        tv("cite_hl", HL_COUNT_JS)
        wait(2100)
        tv("cite_hl0", HL_COUNT_JS)

    js("document.querySelector('#ai-panel [data-action=close-ai-panel]').click()")
    wait(900)
    ev(
        "closed",
        "({open:!document.querySelector('#ai-panel').hidden,"
        "cls:document.body.classList.contains('ai-panel-open')})",
    )
    tv("w2", "String(window.innerWidth)")

    js("document.querySelector('#btn-ai').click()")
    wait(1200)
    ev(
        "settings",
        "({sheet:!!document.querySelector('#ai-sheet'),"
        "ctx:(document.querySelector('#set-ai-context')||{}).value,"
        "en:(document.querySelector('#set-ai-enabled')||{}).value})",
    )
    js(
        "(()=>{const el=document.querySelector('#set-ai-context');el.value='0';"
        "el.dispatchEvent(new Event('change',{bubbles:true}));})()"
    )
    js("document.querySelector('[data-action=ai-save-config]').click()")
    wait(1100)
    ev(
        "save_ctx",
        "({sheet:!!document.querySelector('#ai-sheet'),"
        "toasts:Array.from(document.querySelectorAll('.toast')).map(t=>t.textContent).join('|').slice(0,90)})",
    )
    js(
        "window.__PINEA__.invoke('ai_status').then(r=>{window.__S8=r})"
        ".catch(e=>{window.__S8={err:String(e)}})"
    )
    wait(800)
    ev("status2", "({c:(window.__S8||{}).context_enabled,err:(window.__S8||{}).err})")
    js(
        "window.__PINEA__.invoke('ai_page_extract').then(r=>{window.__S9={ok:true}})"
        ".catch(e=>{window.__S9={err:String(e)}})"
    )
    wait(800)
    ev("blocked", "({ok:(window.__S9||{}).ok,err:(window.__S9||{}).err})")
    js(
        "window.__PINEA__.invoke('ai_page_tables').then(r=>{window.__S10={ok:true}})"
        ".catch(e=>{window.__S10={err:String(e)}})"
    )
    wait(800)
    ev("blocked_t", "({ok:(window.__S10||{}).ok,err:(window.__S10||{}).err})")
    wait(300)
    return lines, ev_keys, tv_keys


def decode(raw):
    try:
        v = json.loads(raw)
    except Exception:
        return raw
    if isinstance(v, str):
        try:
            inner = json.loads(v)
            if isinstance(inner, (dict, list)):
                return inner
        except Exception:
            pass
        return v
    return v


def main():
    if not os.path.isfile(BIN):
        print(f"找不到 debug 二进制: {BIN}\n先运行: cargo build --manifest-path src/Cargo.toml")
        return 2
    if not IS_WIN and not IS_MAC:
        print("本脚本只支持 Windows / macOS 隔离路径")
        return 2

    srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()

    root = tempfile.mkdtemp(prefix="pinea-ai-page-verify-")
    dl_dir = os.path.join(root, "downloads")
    os.makedirs(dl_dir, exist_ok=True)
    env = dict(os.environ)
    if IS_WIN:
        appdata = os.path.join(root, "appdata")
        localappdata = os.path.join(root, "localappdata")
        os.makedirs(appdata, exist_ok=True)
        os.makedirs(localappdata, exist_ok=True)
        env["APPDATA"] = appdata
        env["LOCALAPPDATA"] = localappdata
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = "--no-sandbox"
        db_path = os.path.join(appdata, "cn.zhangjh.pinea", "pinea.db")
    else:
        home = os.path.join(root, "home")
        os.makedirs(home, exist_ok=True)
        env["HOME"] = home
        db_path = os.path.join(
            home, "Library", "Application Support", "cn.zhangjh.pinea", "pinea.db"
        )

    script_lines, ev_keys, tv_keys = build_script(port, dl_dir)
    script_path = os.path.join(root, "e2e.txt")
    with open(script_path, "w", encoding="utf-8") as f:
        f.write("\n".join(script_lines) + "\n")
    env["PINEA_E2E"] = script_path
    env["PINEA_E2E_NO_MENU"] = "1"
    env["PINEA_E2E_NO_AUTOLOCK"] = "1"

    proc = subprocess.Popen(
        [BIN],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        stdin=subprocess.DEVNULL,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    lines, deadline = [], time.time() + 150
    try:
        for line in proc.stdout:
            line = line.rstrip()
            lines.append(line)
            print(line, flush=True)
            if "E2E_DONE" in line or time.time() > deadline:
                break
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except Exception:
            proc.kill()
        srv.shutdown()
        srv.server_close()

    evals = [
        decode(l[len("E2E_EVAL ") :].strip()) for l in lines if l.startswith("E2E_EVAL ")
    ]
    tabevals = [
        decode(l[len("E2E_TABEVAL ") :].strip())
        for l in lines
        if l.startswith("E2E_TABEVAL ")
    ]
    E = dict(zip(ev_keys, evals))
    T = dict(zip(tv_keys, tabevals))

    checks = []

    def check(name, ok, detail=""):
        checks.append((name, bool(ok)))
        print(("PASS " if ok else "FAIL ") + name + (f"  :: {detail}" if detail else ""))

    c0 = E.get("init") or {}
    check(
        "初始状态：未配置 Key、未启用、页面上下文默认开启",
        c0.get("k") is False
        and c0.get("e") is False
        and c0.get("c") is True
        and c0.get("w") == 30,
        json.dumps(c0, ensure_ascii=False),
    )
    c1 = E.get("cfg") or {}
    check(
        "保存配置：enabled / 模型 / context_enabled=true",
        c1.get("e") is True
        and c1.get("m") == "mock-model"
        and c1.get("c") is True
        and not c1.get("err"),
        json.dumps(c1, ensure_ascii=False),
    )
    if IS_WIN:
        c2 = E.get("key") or {}
        check(
            "保存 Key：DPAPI 后端、key_configured=true",
            c2.get("k") is True and c2.get("b") == "dpapi" and not c2.get("err"),
            json.dumps(c2, ensure_ascii=False),
        )
    cdl = E.get("dl") or {}
    check(
        "设置下载目录到隔离临时目录",
        cdl.get("ok") is True and not cdl.get("err"),
        json.dumps(cdl, ensure_ascii=False),
    )

    t_inject = T.get("inject")
    if not isinstance(t_inject, dict):
        try:
            t_inject = json.loads(t_inject)
        except Exception:
            t_inject = {}
    t_inject = t_inject or {}
    check(
        "页面注入：__qz.aiExtract/aiTables/aiReveal 存在，页面无 __PINEA__/__TAURI_INTERNALS__",
        t_inject.get("qz") == "object"
        and t_inject.get("ex") == "function"
        and t_inject.get("tb") == "function"
        and t_inject.get("rv") == "function"
        and t_inject.get("pinea") == "undefined"
        and t_inject.get("tauri") == "undefined"
        and t_inject.get("title") == "服务条款"
        and t_inject.get("lang") == "zh-CN"
        and t_inject.get("script") is True,
        json.dumps(t_inject, ensure_ascii=False),
    )

    ex = E.get("extract") or {}
    bstr = str(ex.get("b", ""))
    check(
        "ai_page_extract：标题/地址/6 段正文，跳过隐藏段与导航页脚",
        ex.get("title") == "服务条款"
        and str(ex.get("url", "")).endswith("/page")
        and ex.get("n") == 6
        and "p1|h1|示例条款" in bstr
        and "p2|p|自动续费条款：" in bstr
        and "p3|p|违约金为订单金额的 20%。" in bstr
        and "隐藏" not in bstr
        and "导航链接" not in bstr
        and "页脚" not in bstr
        and isinstance(ex.get("chars"), int)
        and ex.get("chars", 0) > 300
        and ex.get("tr") is False
        and not ex.get("err"),
        json.dumps(ex, ensure_ascii=False),
    )
    exs = E.get("extract_sel") or {}
    check(
        "ai_page_extract 携带当前选区文本",
        "违约金为订单金额的 20%。" in str(exs.get("sel", "")) and not exs.get("err"),
        json.dumps(exs, ensure_ascii=False),
    )

    tb = E.get("tables") or {}
    tlist = tb.get("t") or []
    check(
        "ai_page_tables：返回表格 t1（价格表 3×2）",
        len(tlist) == 1
        and tlist[0].get("id") == "t1"
        and tlist[0].get("c") == "价格表"
        and tlist[0].get("r")
        == [["名称", "价格"], ["基础版", "10"], ["专业版", "20"]]
        and tlist[0].get("t") is False
        and not tb.get("err"),
        json.dumps(tb, ensure_ascii=False),
    )

    ex_file = E.get("export") or {}
    exp_path = str(ex_file.get("path") or "")
    csv_ok = False
    csv_detail = exp_path
    try:
        raw_csv = open(exp_path, "rb").read()
        csv_ok = raw_csv.startswith(b"\xef\xbb\xbf") and raw_csv.decode("utf-8-sig") == (
            "名称,价格\r\n基础版,10\r\n专业版,20"
        )
        csv_detail = f"bom={raw_csv[:3].hex()} bytes={len(raw_csv)}"
    except Exception as exc:
        csv_detail = f"{exp_path} {exc}"
    check(
        "ai_export_table：CSV 写到下载目录（UTF-8 BOM + CRLF，含全部行）",
        os.path.dirname(os.path.normpath(exp_path)) == os.path.normpath(dl_dir)
        and os.path.isfile(exp_path)
        and csv_ok
        and not ex_file.get("err"),
        csv_detail,
    )

    rv = E.get("reveal") or {}
    check(
        "ai_page_reveal：插入高亮框，1.6s 后自动移除",
        rv.get("ok") is True
        and not rv.get("err")
        and str(T.get("hl1")) == "1"
        and str(T.get("hl0")) == "0",
        f"reveal={rv} hl1={T.get('hl1')} hl0={T.get('hl0')}",
    )

    panel = E.get("panel") or {}
    check(
        "顶栏按钮打开 AI 对话面板：显示页标题与上下文提示",
        panel.get("open") is True
        and panel.get("cls") is True
        and panel.get("page") == "服务条款"
        and "将读取当前页正文作为上下文" in str(panel.get("ctx", "")),
        json.dumps(panel, ensure_ascii=False),
    )
    w0 = t_inject.get("w")
    w1 = int(str(T.get("w1") or 0))
    w2 = int(str(T.get("w2") or 0))
    check(
        "打开面板后页面 webview 宽度收缩约 380px",
        isinstance(w0, int) and 350 <= (w0 - w1) <= 410,
        f"w0={w0} w1={w1} diff={w0 - w1 if isinstance(w0, int) else None}",
    )

    bub = T.get("bubble")
    if not isinstance(bub, dict):
        try:
            bub = json.loads(bub)
        except Exception:
            bub = {}
    bub = bub or {}
    check(
        "划词弹出 Shadow DOM 气泡（解释/翻译/总结/提取）",
        bub.get("has") is True
        and bub.get("labels")
        == ["explain:解释", "translate:翻译", "summarize:总结", "extract:提取"]
        and bub.get("z") == "2147483646",
        json.dumps(bub, ensure_ascii=False),
    )

    if IS_WIN:
        check(
            "点击气泡后气泡移除（桥已发出）",
            str(T.get("bubble_gone")) == "false",
            str(T.get("bubble_gone")),
        )
        ex1 = E.get("explain") or {}
        ch1 = ex1.get("ch") or []
        check(
            "划词「解释」：进入面板并流式输出，引用渲染为可点击 p2/p3",
            len(ch1) == 1
            and ch1[0] >= 2
            and ex1.get("cites") == ["p2", "p3"]
            and "【解释】" in str(ex1.get("user", ""))
            and "自动续费条款" in str(ex1.get("user", ""))
            and "自动续费条款见" in str(ex1.get("last", ""))
            and "违约金为" in str(ex1.get("last", "")),
            json.dumps(ex1, ensure_ascii=False),
        )
        check(
            "划词「解释」后上下文已读取 6 段",
            "已读取 6 段" in str(ex1.get("ctx", "")),
            str(ex1.get("ctx")),
        )

        qa = E.get("qa") or {}
        ch2 = qa.get("ch") or []
        cites2 = qa.get("cites") or []
        check(
            "页面问答：发送问题并流式输出，引用可点击",
            len(ch2) == 2
            and all(c >= 2 for c in ch2)
            and qa.get("user") == "续费有什么限制？"
            and "自动续费条款见" in str(qa.get("last", ""))
            and "违约金为" in str(qa.get("last", ""))
            and cites2.count("p2") >= 2
            and cites2.count("p3") >= 2,
            json.dumps(qa, ensure_ascii=False),
        )
        check(
            "页面问答后面板显示页标题/已读取段数",
            qa.get("page") == "服务条款" and "已读取 6 段" in str(qa.get("ctx", "")),
            f"page={qa.get('page')} ctx={qa.get('ctx')}",
        )
        check(
            "点击回答中的引用回到页面高亮对应段落，1.6s 后移除",
            str(T.get("cite_hl")) == "1" and str(T.get("cite_hl0")) == "0",
            f"cite_hl={T.get('cite_hl')} cite_hl0={T.get('cite_hl0')}",
        )

    closed = E.get("closed") or {}
    check(
        "关闭面板：隐藏并移除 body 类",
        closed.get("open") is False and closed.get("cls") is False,
        json.dumps(closed, ensure_ascii=False),
    )
    check(
        "关闭面板后页面 webview 宽度恢复",
        isinstance(w0, int) and abs(w2 - w0) <= 2,
        f"w0={w0} w2={w2}",
    )

    st = E.get("settings") or {}
    check(
        "AI 设置浮层：页面上下文开关回显为允许（1）、启用为 1",
        st.get("sheet") is True and st.get("ctx") == "1" and st.get("en") == "1",
        json.dumps(st, ensure_ascii=False),
    )
    sc = E.get("save_ctx") or {}
    check(
        "在设置浮层关闭页面上下文并保存：提示「AI 设置已保存」",
        "AI 设置已保存" in str(sc.get("toasts", "")),
        json.dumps(sc, ensure_ascii=False),
    )
    st2 = E.get("status2") or {}
    check(
        "ai_status.context_enabled 变为 false",
        st2.get("c") is False and not st2.get("err"),
        json.dumps(st2, ensure_ascii=False),
    )
    bl = E.get("blocked") or {}
    blt = E.get("blocked_t") or {}
    check(
        "关闭页面上下文后 ai_page_extract / ai_page_tables 被拒并提示先开启",
        (not bl.get("ok"))
        and "已在 AI 设置中关闭页面上下文" in str(bl.get("err", ""))
        and (not blt.get("ok"))
        and "已在 AI 设置中关闭页面上下文" in str(blt.get("err", "")),
        f"extract={bl.get('err')} tables={blt.get('err')}",
    )

    if IS_WIN:
        check(
            "mock 服务端收到 2 次请求（划词解释 + 页面问答，流式 + Bearer Key）",
            len(REQ_LOG) == 2
            and all(
                r["path"] == "/v1/chat/completions"
                and r["auth"] == f"Bearer {AI_KEY}"
                and r["model"] == "mock-model"
                and r["stream"] is True
                and r["include_usage"] is True
                for r in REQ_LOG
            ),
            f"count={len(REQ_LOG)}",
        )
        if len(REQ_LOG) == 2:
            r_explain, r_qa = REQ_LOG
            sys1 = str((r_explain["messages"] or [{}])[0].get("content", ""))
            last1 = r_explain["messages"][-1] if r_explain["messages"] else {}
            check(
                "划词解释请求：system 含页面段落上下文与解释指令，user 为选中的文本",
                "请解释用户选中的术语或片段" in sys1
                and "页面标题：服务条款" in sys1
                and "[p2] 自动续费条款" in sys1
                and "隐藏段落" not in sys1
                and last1.get("role") == "user"
                and "选中的文本：" in str(last1.get("content", ""))
                and "自动续费条款" in str(last1.get("content", "")),
                f"sys_len={len(sys1)} user={last1.get('content')}",
            )
            sys2 = str((r_qa["messages"] or [{}])[0].get("content", ""))
            last2 = r_qa["messages"][-1] if r_qa["messages"] else {}
            hist2 = r_qa["messages"][1:-1] if len(r_qa["messages"]) > 2 else []
            check(
                "页面问答请求：system 含规则/标题/段落/表格文本，最后一轮为问题，历史含上一轮回答",
                "你是松针浏览器的页面理解助手" in sys2
                and "页面标题：服务条款" in sys2
                and "页面正文（方括号内为段落编号）" in sys2
                and "[p2] 自动续费条款" in sys2
                and "价格表：" in sys2
                and "隐藏段落" not in sys2
                and last2.get("role") == "user"
                and last2.get("content") == "续费有什么限制？"
                and any(
                    m.get("role") == "assistant"
                    and MOCK_REPLY in str(m.get("content", ""))
                    for m in hist2
                ),
                f"sys_len={len(sys2)} last={last2.get('content')} hist={len(hist2)}",
            )

    try:
        conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)

        def get_setting(key):
            row = conn.execute(
                "SELECT value FROM settings WHERE key=?", (key,)
            ).fetchone()
            return row[0] if row else None

        check(
            "SQLite：ai_context_enabled=0、ai_enabled=1、ai_model=mock-model 落盘",
            get_setting("ai_context_enabled") == "0"
            and get_setting("ai_enabled") == "1"
            and get_setting("ai_model") == "mock-model",
            f"ctx={get_setting('ai_context_enabled')} en={get_setting('ai_enabled')} model={get_setting('ai_model')}",
        )
        usage = conn.execute(
            "SELECT COUNT(*), COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0) FROM ai_usage"
        ).fetchone()
        if IS_WIN:
            check(
                "SQLite：ai_usage 2 条、输入 240 / 输出 60 tokens",
                usage[0] == 2
                and usage[1] == USAGE_PROMPT * 2
                and usage[2] == USAGE_COMPLETION * 2,
                str(usage),
            )
        conn.close()
    except Exception as exc:
        check("读取 SQLite 校验配置落盘", False, str(exc))

    if not IS_WIN:
        print(
            "\n注意：macOS E2E 隔离环境跳过钥匙串，未验证划词对话、页面问答与引用定位；"
            "这些链路需真机手动验证（Windows 已覆盖）。"
        )

    passed = sum(1 for c in checks if c[1])
    print(f"\n{passed}/{len(checks)} passed")
    return 0 if passed == len(checks) else 1


if __name__ == "__main__":
    sys.exit(main())
