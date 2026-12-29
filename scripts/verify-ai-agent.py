#!/usr/bin/env python3
"""任务代理（P1-2）实机验证：结构化快照、动作执行、人工确认、停止熔断、
审计日志与成品 UI 全链路（本地 SSE mock，不需要真实 API Key）。

用法：
    cargo build --manifest-path src/Cargo.toml
    python scripts/verify-ai-agent.py

做法：
- 本地 HTTP 服务提供测试页 `/page`（链接、按钮、输入框）与 OpenAI 兼容 SSE
  mock（按请求序号返回预设决策：scroll → type → extract → done；后续请求
  一律 scroll，用于验证停止熔断）；
- 以隔离数据目录启动 debug 版松针（PINEA_E2E 脚本驱动），验证：
  1. 页面注入脚本 `window.__qz.agentSnapshot/agentAct` 存在，页面无壳运行时；
  2. 快照返回带 `eN` 引用的元素清单（含 input 的 textbox 与「提交订单」按钮）；
  3. 面板「任务」模式启动任务：出现停止按钮、步骤时间线逐步追加；
  4. 写入表单触发确认卡片，点「允许」后任务继续并真正写入页面输入框；
  5. 任务以 done 收尾，摘要显示在面板；
  6. 第二次任务点「停止」后状态进入 cancelled（一键熔断）；
  7. 退出后读 SQLite：`ai_agent_log` 有 start/动作/approved/finish 行，
     `ai_usage` 记 feature='agent' 的调用。
- macOS：E2E 隔离环境跳过系统钥匙串、无法保存 Key，只验证页面注入与面板任务
  模式入口；完整链路需 Windows 实机或 macOS 手动验证。
"""

import json
import os
import platform
import sqlite3
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
IS_WIN = platform.system() == "Windows"
IS_MAC = platform.system() == "Darwin"
BIN = os.path.join(ROOT, "src", "target", "debug", "pinea.exe" if IS_WIN else "pinea")

AI_KEY = "sk-local-agent-test-key"
USAGE_PROMPT = 150
USAGE_COMPLETION = 40

DECISIONS = [
    {"thought": "先向下滚动确认列表", "action": "scroll", "dy": 400},
    {"thought": "把搜索词填入输入框", "action": "type", "ref": "e4", "text": "PINEA"},
    {"thought": "读取已写入的输入框确认", "action": "extract", "ref": "e4"},
    {"thought": "搜索词已填好，任务完成", "action": "done", "summary": "已填入搜索词 PINEA"},
]
LOOP_DECISION = {"thought": "继续向下滚动", "action": "scroll", "dy": 120}

PAGE_HTML = """<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<title>任务代理测试页</title>
<style>body{font:16px/1.6 sans-serif;max-width:720px;margin:20px auto;padding:0 20px}
button,input{font:inherit}</style></head><body>
<nav><a id="nav" href="/x">导航</a></nav>
<main>
  <button id="plain" type="button">普通按钮</button>
  <a id="next" href="/next">下一页</a>
  <input id="q" type="text" placeholder="搜索">
  <button id="submit" type="button">提交订单</button>
</main>
<div style="height:1600px"></div>
</body></html>"""

REQ_LOG = []


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, *args):
        pass

    def _send(self, code, ctype, payload):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        if self.path.split("?")[0] == "/page":
            self._send(200, "text/html; charset=utf-8", PAGE_HTML.encode("utf-8"))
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
                "messages": body.get("messages") or [],
            }
        )
        idx = len(REQ_LOG) - 1
        decision = DECISIONS[idx] if idx < len(DECISIONS) else LOOP_DECISION
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream; charset=utf-8")
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()
        for part in ["```json\n", json.dumps(decision, ensure_ascii=False), "\n```"]:
            data = json.dumps({"choices": [{"delta": {"content": part}}]}, ensure_ascii=False)
            self.wfile.write(f"data: {data}\n\n".encode("utf-8"))
            self.wfile.flush()
            time.sleep(0.03)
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


def build_script(port):
    base = f"http://127.0.0.1:{port}/v1"
    page_url = f"http://127.0.0.1:{port}/page"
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
        "window.__AG={steps:[],confirms:[],states:[]};"
        "window.__PINEA__.listen('agent-step',e=>window.__AG.steps.push(e.payload));"
        "window.__PINEA__.listen('agent-confirm',e=>window.__AG.confirms.push(e.payload));"
        "window.__PINEA__.listen('agent-state',e=>window.__AG.states.push(e.payload));"
    )
    wait(300)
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
        ev("key", "({k:(window.__S2||{}).key_configured,err:(window.__S2||{}).err})")

    lines.append("open " + page_url)
    wait(8000)
    tv(
        "inject",
        "JSON.stringify({qz:typeof window.__qz,"
        "sn:typeof (window.__qz||{}).agentSnapshot,"
        "act:typeof (window.__qz||{}).agentAct,"
        "pinea:typeof window.__PINEA__,title:document.title})",
    )
    tv(
        "snapshot",
        "JSON.stringify((()=>{const s=JSON.parse(window.__qz.agentSnapshot());"
        "return {n:(s.elements||[]).length,"
        "refs:(s.elements||[]).map(e=>e.ref+'|'+e.role+'|'+e.name+'|'+e.type).join(';'),"
        "tr:!!s.truncated,err:s.error||'',sy:s.scrollY|0,sh:s.scrollH|0};})())",
    )

    js("document.querySelector('#btn-ai-panel').click()")
    wait(1000)
    js("document.querySelector('#ai-mode [data-mode=\"task\"]').click()")
    wait(500)
    ev(
        "task_mode",
        "({open:!document.querySelector('#ai-panel').hidden,"
        "body:!document.querySelector('#ai-agent-body').hidden,"
        "chat:document.querySelector('#ai-chat-body').hidden,"
        "run:!!document.querySelector('[data-action=\"ai-agent-run\"]')})",
    )
    js(
        "(()=>{const t=document.querySelector('#ai-agent-goal');"
        "t.value='把搜索词填进输入框';t.dispatchEvent(new Event('input',{bubbles:true}));"
        "document.querySelector('[data-action=\"ai-agent-run\"]').click();})()"
    )
    wait(1800)
    ev(
        "confirm",
        "({has:!!document.querySelector('.ai-agent-confirm'),"
        "text:((document.querySelector('.ai-agent-confirm')||{}).textContent||'').slice(0,160),"
        "steps:document.querySelectorAll('.ai-agent-step').length,"
        "running:!!document.querySelector('[data-action=\"ai-agent-stop\"]'),"
        "list:window.__AG.confirms.map(c=>c.action+'|'+(c.name||'')+'|'+(c.reason||'').slice(0,40)).join(';')})",
    )
    js(
        "(()=>{const b=document.querySelector('[data-action=\"ai-agent-approve\"]');"
        "if(b)b.click();window.__AP=!!b;})()"
    )
    wait(5500)
    ev(
        "done",
        "({steps:Array.from(document.querySelectorAll('.ai-agent-step')).map(e=>e.textContent.replace(/\\s+/g,' ').trim()).join(' || '),"
        "states:window.__AG.states.map(s=>s.state+'@'+s.step).join(','),"
        "summary:((document.querySelector('.ai-agent-summary')||{}).textContent||''),"
        "run:!!document.querySelector('[data-action=\"ai-agent-run\"]'),"
        "stop:!!document.querySelector('[data-action=\"ai-agent-stop\"]')})",
    )
    tv("typed", "String((document.getElementById('q')||{}).value||'')")

    # ---- 第二次任务：验证停止熔断（走 UI 启动，确保界面进入运行态） ----
    js(
        "(()=>{const t=document.querySelector('#ai-agent-goal');"
        "t.value='继续滚动直到我停止';t.dispatchEvent(new Event('input',{bubbles:true}));"
        "document.querySelector('[data-action=\"ai-agent-run\"]').click();})()"
    )
    wait(2400)
    ev(
        "second",
        "({running:!!document.querySelector('[data-action=\"ai-agent-stop\"]'),"
        "id:((window.__AG.states[window.__AG.states.length-1]||{}).taskId||''),"
        "states:window.__AG.states.map(s=>s.state).join(',')})",
    )
    js(
        "(()=>{const b=document.querySelector('[data-action=\"ai-agent-stop\"]');"
        "if(b)b.click();window.__STOP=!!b;})()"
    )
    wait(1800)
    ev(
        "stopped",
        "({states:window.__AG.states.map(s=>s.state).join(','),"
        "last:(window.__AG.states[window.__AG.states.length-1]||{}),"
        "run:!!document.querySelector('[data-action=\"ai-agent-run\"]')})",
    )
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

    root = tempfile.mkdtemp(prefix="pinea-ai-agent-verify-")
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

    script_lines, ev_keys, tv_keys = build_script(port)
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
    lines, deadline = [], time.time() + 180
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

    def as_dict(v):
        if isinstance(v, dict):
            return v
        try:
            return json.loads(v)
        except Exception:
            return {}

    t_inject = as_dict(T.get("inject"))
    check(
        "页面注入：__qz.agentSnapshot/agentAct 存在，页面无壳运行时",
        t_inject.get("qz") == "object"
        and t_inject.get("sn") == "function"
        and t_inject.get("act") == "function"
        and t_inject.get("pinea") == "undefined"
        and t_inject.get("title") == "任务代理测试页",
        json.dumps(t_inject, ensure_ascii=False),
    )

    t_snap = as_dict(T.get("snapshot"))
    refs = str(t_snap.get("refs", ""))
    check(
        "结构化快照：元素带 eN 引用（含输入框与提交按钮），滚动信息可用",
        int(t_snap.get("n") or 0) >= 5
        and "|textbox|" in refs
        and "提交订单" in refs
        and "|link|" in refs
        and t_snap.get("tr") is False
        and not t_snap.get("err")
        and int(t_snap.get("sh") or 0) > int(t_snap.get("sy") or 0),
        json.dumps(t_snap, ensure_ascii=False),
    )

    if IS_WIN:
        c1 = as_dict(E.get("cfg"))
        check(
            "保存 AI 配置：enabled / mock 模型",
            c1.get("e") is True and c1.get("m") == "mock-model" and not c1.get("err"),
            json.dumps(c1, ensure_ascii=False),
        )
        c2 = as_dict(E.get("key"))
        check(
            "保存 Key：DPAPI 可读",
            c2.get("k") is True and not c2.get("err"),
            json.dumps(c2, ensure_ascii=False),
        )

    mode = as_dict(E.get("task_mode"))
    check(
        "面板任务模式：任务体显示、问答体隐藏、开始按钮就绪",
        mode.get("open") is True
        and mode.get("body") is True
        and mode.get("chat") is True
        and mode.get("run") is True,
        json.dumps(mode, ensure_ascii=False),
    )

    if IS_WIN:
        cf = as_dict(E.get("confirm"))
        check(
            "写入表单转人工确认：确认卡片出现且任务保持运行",
            cf.get("has") is True
            and "填写" in str(cf.get("text", ""))
            and cf.get("running") is True
            and "type|" in str(cf.get("list", "")),
            json.dumps(cf, ensure_ascii=False),
        )

        dn = as_dict(E.get("done"))
        states = str(dn.get("states", ""))
        steps = str(dn.get("steps", ""))
        check(
            "任务收尾：状态 done、摘要可见、步骤含滚动/填写/读取/完成",
            "done@" in states
            and "已填入搜索词 PINEA" in str(dn.get("summary", ""))
            and dn.get("run") is True
            and dn.get("stop") is False
            and "滚动" in steps
            and "填写" in steps
            and "读取" in steps
            and "完成" in steps,
            json.dumps(dn, ensure_ascii=False),
        )

        check(
            "动作真实写入页面：输入框值变为 PINEA",
            str(T.get("typed") or "") == "PINEA",
            f"value={T.get('typed')}",
        )

        check(
            "模型请求：system 含注入隔离声明，user 含目标与元素引用",
            len(REQ_LOG) >= 4
            and all(
                "不可信数据" in str((m.get("messages") or [{}])[0].get("content", ""))
                and "任务目标：" in str((m.get("messages") or [{}, {}])[1].get("content", ""))
                for m in REQ_LOG[:4]
            )
            and "[e4] textbox" in str((REQ_LOG[0].get("messages") or [{}, {}])[1].get("content", "")),
            f"requests={len(REQ_LOG)}",
        )

        st = as_dict(E.get("stopped"))
        second = as_dict(E.get("second"))
        check(
            "一键熔断：第二次任务点停止后进入 cancelled",
            second.get("running") is True
            and "cancelled" in str(st.get("states", ""))
            and (st.get("last") or {}).get("state") == "cancelled"
            and st.get("run") is True,
            json.dumps({"second": second, "stopped": st}, ensure_ascii=False),
        )

        # 退出后读审计库
        try:
            conn = sqlite3.connect(db_path)
            rows = conn.execute(
                "SELECT step, action, target, permission, outcome FROM ai_agent_log ORDER BY id"
            ).fetchall()
            usage = conn.execute(
                "SELECT COUNT(*), COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0) "
                "FROM ai_usage WHERE feature='agent'"
            ).fetchone()
            conn.close()
        except Exception as e:
            rows, usage = [], (0, 0, 0)
            print(f"读取 SQLite 失败: {e}")
        actions = [r[1] for r in rows]
        check(
            "审计日志：ai_agent_log 有 start/动作/approved/finish 行",
            "start" in actions
            and "scroll" in actions
            and "type" in actions
            and "extract" in actions
            and "done" in actions
            and "finish" in actions
            and any(r[1] == "type" and r[3] == "confirm" and r[4] == "approved" for r in rows)
            and any(r[1] == "type" and r[4] == "ok" for r in rows),
            f"rows={rows}",
        )
        calls, pt, ct = usage[0], usage[1], usage[2]
        check(
            "用量记账：ai_usage 记 feature='agent' 调用与服务端 tokens",
            calls >= 4 and pt >= USAGE_PROMPT and ct >= USAGE_COMPLETION,
            f"calls={calls} prompt={pt} completion={ct}",
        )
    else:
        print("macOS：E2E 隔离环境无法保存 Key，跳过任务执行链路（需 Windows 实机或手动验证）")

    passed = sum(1 for _, ok in checks if ok)
    print(f"\n{passed}/{len(checks)} 项通过")
    return 0 if passed == len(checks) else 1


if __name__ == "__main__":
    raise SystemExit(main())
