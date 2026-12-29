#!/usr/bin/env python3
"""AI 通道（P1-1）实机验证：密钥存储、流式 SSE、token 用量记账、AI 配置浮层 UI 链路。

用法：
    cargo build --manifest-path src/Cargo.toml
    python scripts/verify-ai.py

做法：
- 起一个本地 OpenAI 兼容 SSE mock 服务（127.0.0.1 随机端口，模型名 `bad-key`
  返回 401），不需要任何真实 API Key；
- 以隔离数据目录启动 debug 版松针（PINEA_E2E 脚本驱动），验证：
  1. 初始状态（未启用、未配置 Key、平台后端）；
  2. 保存配置（Base URL / 模型）；
  3. 保存 API Key（Windows：DPAPI 密文落 settings，非明文；macOS：E2E 隔离
     环境跳过系统钥匙串，只验证报错路径，流式链路需真机手动验证）；
  4. 流式对话：多个 SSE 增量经 ai-stream 事件累积，返回文本与服务端上报的 usage；
  5. 用量记账：calls / prompt_tokens / completion_tokens（只取服务端 usage，
     不做费用估算与预算熔断）；
  6. 401 错误文案；
  7. 清除 Key 后请求被拒；
  8. 顶栏 AI 入口打开独立配置浮层，在输入框填 Key 且表单模型改为 bad-key 后
     点「测试连接」：用表单值临时请求（401 失败），不保存 Key 与配置；恢复模型为
     mock-model 再测成功，Key 状态仍为未配置、输入框保留、用量刷新为 2 次调用，
     toast 挂在浮层上方（#toast-layer），侧栏无重复节点；再点「保存 AI 设置」
     才把 Key 与配置落盘；
  9. 进程退出后直接读 SQLite：secret.ai_api_key 非明文、ai_usage 2 行。

macOS 说明：E2E 调试构建在 PINEA_E2E 下跳过登录钥匙串（与 vault 一致），
所以 Key 存取与流式链路在 macOS 上不会被本脚本覆盖；输出会明确标注。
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

AI_KEY = "sk-local-test-key"
MOCK_REPLY = "连接正常，来自本地流式模拟。"

REQ_LOG = []


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, *args):
        pass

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
                "accept": self.headers.get("Accept", ""),
                "model": body.get("model"),
                "stream": body.get("stream"),
                "include_usage": (body.get("stream_options") or {}).get("include_usage"),
                "messages": body.get("messages"),
            }
        )
        if body.get("model") == "bad-key":
            payload = json.dumps({"error": {"message": "invalid api key"}}).encode()
            self.send_response(401)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream; charset=utf-8")
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()
        for part in ["连接", "正常", "，来自本地流式模拟。"]:
            data = json.dumps(
                {"choices": [{"delta": {"content": part}}]}, ensure_ascii=False
            )
            self.wfile.write(f"data: {data}\n\n".encode("utf-8"))
            self.wfile.flush()
            time.sleep(0.12)
        usage = json.dumps(
            {
                "choices": [],
                "usage": {
                    "prompt_tokens": 100,
                    "completion_tokens": 50,
                    "total_tokens": 150,
                },
            }
        )
        self.wfile.write(f"data: {usage}\n\n".encode("utf-8"))
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()


def build_script(port):
    base = f"http://127.0.0.1:{port}/v1"
    lines = [
        "wait 1500",
        # 额外挂一个 ai-stream 监听：累积文本并统计收到几次增量
        "js window.__R={}; window.__CH={}; window.__PINEA__.listen('ai-stream',(e)=>{const p=e.payload||{}; window.__R[p.stream_id]=(window.__R[p.stream_id]||'')+p.delta; window.__CH[p.stream_id]=(window.__CH[p.stream_id]||0)+1;});",
        "wait 300",
        # 1) 初始状态
        "js window.__PINEA__.invoke('ai_status').then(r=>{window.__S0=r}).catch(e=>{window.__S0={err:String(e)}})",
        "wait 800",
        "evalq ({k:(window.__S0||{}).key_configured,e:(window.__S0||{}).enabled,b:(window.__S0||{}).key_backend,w:(window.__S0||{}).window_days,err:(window.__S0||{}).err})",
        # 2) 保存配置
        f"js window.__PINEA__.invoke('ai_save_config',{{patch:{{enabled:true,baseUrl:'{base}',model:'mock-model'}}}}).then(r=>{{window.__S1=r}}).catch(e=>{{window.__S1={{err:String(e)}}}})",
        "wait 800",
        "evalq ({e:(window.__S1||{}).enabled,u:(window.__S1||{}).base_url,m:(window.__S1||{}).model,err:(window.__S1||{}).err})",
    ]
    if not IS_WIN:
        # macOS / Linux：E2E 下跳过系统钥匙串，只验证报错路径
        lines += [
            f"js window.__PINEA__.invoke('ai_save_key',{{key:'{AI_KEY}'}}).then(r=>{{window.__S2=r}}).catch(e=>{{window.__S2={{err:String(e)}}}})",
            "wait 800",
            "evalq ({err:(window.__S2||{}).err})",
            "js window.__ERR=''; window.__PINEA__.invoke('ai_chat',{streamId:'s1',messages:[{role:'user',content:'你好'}]}).then(r=>{window.__ERR='OK'}).catch(e=>{window.__ERR=String(e)})",
            "wait 900",
            "evalq window.__ERR",
        ]
        return lines

    lines += [
        # 3) 保存 Key（DPAPI）
        f"js window.__PINEA__.invoke('ai_save_key',{{key:'{AI_KEY}'}}).then(r=>{{window.__S2=r}}).catch(e=>{{window.__S2={{err:String(e)}}}})",
        "wait 800",
        "evalq ({k:(window.__S2||{}).key_configured,b:(window.__S2||{}).key_backend,err:(window.__S2||{}).err})",
        # 4) 流式对话
        "js window.__CHAT=null; window.__PINEA__.invoke('ai_chat',{streamId:'s1',messages:[{role:'user',content:'你好'}],feature:'test'}).then(r=>{window.__CHAT=r}).catch(e=>{window.__CHAT={err:String(e)}})",
        "wait 1800",
        "evalq ({ok:(window.__CHAT||{}).ok,text:(window.__CHAT||{}).text,pt:(window.__CHAT||{}).prompt_tokens,ct:(window.__CHAT||{}).completion_tokens,stream:window.__R.s1,chunks:window.__CH.s1,err:(window.__CHAT||{}).err})",
        # 5) 用量状态
        "js window.__PINEA__.invoke('ai_status').then(r=>{window.__S3=r}).catch(e=>{window.__S3={err:String(e)}})",
        "wait 800",
        "evalq ({calls:(window.__S3||{}).calls,pt:(window.__S3||{}).prompt_tokens,ct:(window.__S3||{}).completion_tokens,err:(window.__S3||{}).err})",
        # 6) 401：模型名换 bad-key 触发 mock 401
        "js window.__PINEA__.invoke('ai_save_config',{patch:{model:'bad-key'}}).then(r=>{window.__S4=r}).catch(e=>{window.__S4={err:String(e)}})",
        "wait 700",
        "js window.__ERR=''; window.__PINEA__.invoke('ai_chat',{streamId:'s2',messages:[{role:'user',content:'你好'}]}).then(r=>{window.__ERR='OK'}).catch(e=>{window.__ERR=String(e)})",
        "wait 1200",
        "evalq window.__ERR",
        # 7) 清除 Key → 请求被拒
        "js window.__PINEA__.invoke('ai_clear_key').then(r=>{window.__S5=r}).catch(e=>{window.__S5={err:String(e)}})",
        "wait 700",
        "evalq ({k:(window.__S5||{}).key_configured,err:(window.__S5||{}).err})",
        "js window.__ERR=''; window.__PINEA__.invoke('ai_chat',{streamId:'s3',messages:[{role:'user',content:'你好'}]}).then(r=>{window.__ERR='OK'}).catch(e=>{window.__ERR=String(e)})",
        "wait 900",
        "evalq window.__ERR",
        # 8) AI 配置浮层 UI 端到端：先恢复已保存的 mock-model（第 6 步改成了 bad-key），
        #    顶栏 AI 按钮打开浮层 → 填 Key、表单模型改成 bad-key → 点「测试连接」
        #    应只用表单值临时请求并 401 失败，不保存 Key/配置；恢复模型 mock-model
        #    再测成功；最后点「保存 AI 设置」才落盘。
        "js window.__PINEA__.invoke('ai_save_config',{patch:{model:'mock-model'}}).then(r=>{window.__S7=r}).catch(e=>{window.__S7={err:String(e)}})",
        "wait 500",
        "js document.querySelector('[data-action=\"open-ai\"]').click()",
        "wait 1000",
        "evalq ({sheet: !!document.querySelector('#ai-sheet'), key: (document.querySelector('#ai-key-state')||{}).textContent})",
        f"js (()=>{{const el=document.querySelector('#set-ai-key'); el.value='{AI_KEY}'; el.dispatchEvent(new Event('input',{{bubbles:true}})); const m=document.querySelector('#set-ai-model'); m.value='bad-key'; m.dispatchEvent(new Event('input',{{bubbles:true}}));}})()",
        "js document.querySelector('[data-action=\"ai-test\"]').click()",
        "wait 2500",
        "evalq ({toast: (document.querySelector('#toast-layer .toast')||{}).textContent||'', out: (document.querySelector('#ai-test-output')||{}).textContent||'', key: (document.querySelector('#ai-key-state')||{}).textContent, input: (document.querySelector('#set-ai-key')||{}).value})",
        "js (()=>{const m=document.querySelector('#set-ai-model'); m.value='mock-model'; m.dispatchEvent(new Event('input',{bubbles:true}));})()",
        "js document.querySelector('[data-action=\"ai-test\"]').click()",
        "wait 3000",
        "evalq (document.querySelector('#ai-test-output')||{}).textContent",
        "evalq (document.querySelector('#ai-usage')||{}).textContent",
        "evalq (document.querySelector('#set-ai-enabled')||{}).value",
        "evalq ({key: (document.querySelector('#ai-key-state')||{}).textContent, input: (document.querySelector('#set-ai-key')||{}).value, toast: (document.querySelector('#toast-layer .toast')||{}).textContent||'', sidebarToasts: document.querySelectorAll('#toasts .toast').length})",
        "js window.__PINEA__.invoke('ai_status').then(r=>{window.__S8=r}).catch(e=>{window.__S8={err:String(e)}})",
        "wait 500",
        "evalq ({k:(window.__S8||{}).key_configured,m:(window.__S8||{}).model,b:(window.__S8||{}).base_url,err:(window.__S8||{}).err})",
        "js document.querySelector('[data-action=\"ai-save-config\"]').click()",
        "wait 1500",
        "evalq ({key: (document.querySelector('#ai-key-state')||{}).textContent, input: (document.querySelector('#set-ai-key')||{}).value, model: (document.querySelector('#set-ai-model')||{}).value, toast: (document.querySelector('#toast-layer .toast')||{}).textContent||''})",
        "js window.__PINEA__.invoke('ai_status').then(r=>{window.__S9=r}).catch(e=>{window.__S9={err:String(e)}})",
        "wait 500",
        "evalq ({k:(window.__S9||{}).key_configured,m:(window.__S9||{}).model,b:(window.__S9||{}).base_url,calls:(window.__S9||{}).calls,err:(window.__S9||{}).err})",
    ]
    return lines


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

    root = tempfile.mkdtemp(prefix="pinea-ai-verify-")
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

    script_path = os.path.join(root, "e2e.txt")
    with open(script_path, "w", encoding="utf-8") as f:
        f.write("\n".join(build_script(port)) + "\n")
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
    lines, deadline = [], time.time() + 120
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
        decode(l[len("E2E_EVAL ") :].strip())
        for l in lines
        if l.startswith("E2E_EVAL ")
    ]

    def at(i):
        return evals[i] if i < len(evals) else None

    checks = []

    def check(name, ok, detail=""):
        checks.append((name, ok))
        print(("PASS " if ok else "FAIL ") + name + (f"  :: {detail}" if detail else ""))

    e0 = at(0) or {}
    check(
        "初始状态：未启用、未配置 Key、平台后端与 30 天窗口",
        e0.get("k") is False
        and e0.get("e") is False
        and e0.get("b") == ("dpapi" if IS_WIN else "keychain")
        and e0.get("w") == 30,
        json.dumps(e0, ensure_ascii=False),
    )

    e1 = at(1) or {}
    check(
        "保存配置：Base URL / 模型生效",
        e1.get("e") is True
        and e1.get("u") == f"http://127.0.0.1:{port}/v1"
        and e1.get("m") == "mock-model",
        json.dumps(e1, ensure_ascii=False),
    )

    if not IS_WIN:
        e2 = at(2) or {}
        check(
            "macOS：E2E 隔离环境跳过系统钥匙串（报错路径）",
            "跳过系统钥匙串" in str(e2.get("err", "")),
            json.dumps(e2, ensure_ascii=False),
        )
        e3 = at(3)
        check(
            "macOS：未配置 Key 时请求被拒",
            isinstance(e3, str) and "尚未配置 API Key" in e3,
            str(e3),
        )
        print("\n注意：macOS 未覆盖流式链路与钥匙串真实存取（E2E 跳过钥匙串），需真机手动验证。")
        ok = all(c[1] for c in checks)
        print(f"\n{sum(1 for c in checks if c[1])}/{len(checks)} passed")
        return 0 if ok else 1

    e2 = at(2) or {}
    check(
        "保存 Key：DPAPI 后端、key_configured=true",
        e2.get("k") is True and e2.get("b") == "dpapi" and not e2.get("err"),
        json.dumps(e2, ensure_ascii=False),
    )

    e3 = at(3) or {}
    check(
        "流式对话：增量经 ai-stream 多次推送并拼成完整文本",
        e3.get("ok") is True
        and e3.get("text") == MOCK_REPLY
        and e3.get("stream") == MOCK_REPLY
        and (e3.get("chunks") or 0) >= 2,
        json.dumps(e3, ensure_ascii=False),
    )
    check(
        "流式对话：token 用量取服务端 usage（100 / 50）",
        e3.get("pt") == 100 and e3.get("ct") == 50,
        json.dumps(e3, ensure_ascii=False),
    )

    e4 = at(4) or {}
    check(
        "ai_status 汇总：1 次调用、tokens 一致",
        e4.get("calls") == 1 and e4.get("pt") == 100 and e4.get("ct") == 50,
        json.dumps(e4, ensure_ascii=False),
    )

    e5 = at(5)
    check(
        "401 错误文案",
        isinstance(e5, str) and ("401" in e5 or "API Key 无效" in e5),
        str(e5),
    )

    e6 = at(6) or {}
    check("清除 Key 后 key_configured=false", e6.get("k") is False, json.dumps(e6))
    e7 = at(7)
    check(
        "清除 Key 后请求被拒",
        isinstance(e7, str) and "尚未配置 API Key" in e7,
        str(e7),
    )

    e8 = at(8) or {}
    check(
        "顶栏 AI 入口打开独立配置浮层（清除后显示 Key 未配置）",
        e8.get("sheet") is True
        and isinstance(e8.get("key"), str)
        and "未配置" in e8.get("key"),
        json.dumps(e8, ensure_ascii=False),
    )
    e9 = at(9) or {}
    check(
        "测试连接只用表单值：模型改 bad-key 后 401 失败且不保存（Key 仍未配置、输入保留）",
        "AI 连接失败" in str(e9.get("toast", ""))
        and ("401" in str(e9.get("toast", "")) or "API Key 无效" in str(e9.get("toast", "")))
        and e9.get("out") == ""
        and "未配置" in str(e9.get("key", ""))
        and e9.get("input") == AI_KEY,
        json.dumps(e9, ensure_ascii=False),
    )
    e10 = at(10)
    check("恢复模型 mock-model 再测：测试连接流式输出完整文本", e10 == MOCK_REPLY, str(e10))
    e11 = at(11)
    check(
        "AI 配置浮层用量刷新：2 次调用、输入 200 / 输出 100 tokens",
        isinstance(e11, str)
        and "2 次调用" in e11
        and "输入 200 / 输出 100 tokens" in e11
        and "花费" not in e11
        and "预算" not in e11,
        str(e11),
    )
    e12 = at(12)
    check("AI 配置浮层启用开关回显为开启", e12 == "1", str(e12))
    e13 = at(13) or {}
    check(
        "测试连接不保存：Key 状态仍未配置、输入框保留；toast 在浮层上方且侧栏无重复",
        isinstance(e13.get("key"), str)
        and "未配置" in e13.get("key", "")
        and e13.get("input") == AI_KEY
        and "AI 连接正常" in str(e13.get("toast", ""))
        and e13.get("sidebarToasts") == 0,
        json.dumps(e13, ensure_ascii=False),
    )
    e14 = at(14) or {}
    check(
        "测试连接不保存已保存配置：ai_status 仍为未配置 Key、模型 mock-model",
        e14.get("k") is False
        and e14.get("m") == "mock-model"
        and e14.get("b") == f"http://127.0.0.1:{port}/v1",
        json.dumps(e14, ensure_ascii=False),
    )
    e15 = at(15) or {}
    check(
        "点「保存 AI 设置」才落盘：Key 状态变为已保存、输入框清空、toast 保存成功",
        isinstance(e15.get("key"), str)
        and "API Key 已保存" in e15.get("key", "")
        and e15.get("input") == ""
        and e15.get("model") == "mock-model"
        and "AI 设置已保存" in str(e15.get("toast", "")),
        json.dumps(e15, ensure_ascii=False),
    )
    e16 = at(16) or {}
    check(
        "保存后 ai_status：Key 已配置、模型与地址正确、用量 2 次",
        e16.get("k") is True
        and e16.get("m") == "mock-model"
        and e16.get("b") == f"http://127.0.0.1:{port}/v1"
        and e16.get("calls") == 2,
        json.dumps(e16, ensure_ascii=False),
    )

    # mock 服务端收到的请求断言
    ok_reqs = [r for r in REQ_LOG if r.get("model") == "mock-model"]
    bad_reqs = [r for r in REQ_LOG if r.get("model") == "bad-key"]
    check(
        "服务端收到 2 次正常请求（流式 + include_usage + Bearer Key）",
        len(ok_reqs) == 2
        and all(
            r["path"] == "/v1/chat/completions"
            and r["auth"] == f"Bearer {AI_KEY}"
            and r["stream"] is True
            and r["include_usage"] is True
            and r["messages"] and r["messages"][0]["role"] == "user"
            for r in ok_reqs
        ),
        f"ok={len(ok_reqs)} bad={len(bad_reqs)}",
    )
    check(
        "测试连接的未保存模型 bad-key 也发到服务端（共 4 次请求：2 正常 + 2 个 401）",
        len(bad_reqs) == 2 and len(REQ_LOG) == 4,
        f"total={len(REQ_LOG)}",
    )

    # 直接读 SQLite 校验落盘形态
    try:
        conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
        row = conn.execute(
            "SELECT value FROM settings WHERE key='secret.ai_api_key'"
        ).fetchone()
        stored = row[0] if row else None
        check(
            "SQLite：API Key 以 DPAPI 密文存 settings，不含明文",
            bool(stored) and AI_KEY not in stored,
            f"len={len(stored) if stored else 0}",
        )
        usage = conn.execute(
            "SELECT COUNT(*), COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0) FROM ai_usage"
        ).fetchone()
        check(
            "SQLite：ai_usage 记 2 条、输入 200 / 输出 100 tokens",
            usage[0] == 2 and usage[1] == 200 and usage[2] == 100,
            str(usage),
        )
        cols = [r[1] for r in conn.execute("PRAGMA table_info(ai_usage)").fetchall()]
        check(
            "SQLite：ai_usage 无费用/估算列",
            "cost_micros" not in cols and "estimated" not in cols,
            str(cols),
        )
        en = conn.execute("SELECT value FROM settings WHERE key='ai_enabled'").fetchone()
        model = conn.execute("SELECT value FROM settings WHERE key='ai_model'").fetchone()
        check(
            "SQLite：ai_enabled=1、ai_model=mock-model 落盘",
            bool(en) and en[0] == "1" and bool(model) and model[0] == "mock-model",
            f"{en} {model}",
        )
        conn.close()
    except Exception as exc:
        check("读取 SQLite 校验落盘形态", False, str(exc))

    passed = sum(1 for c in checks if c[1])
    print(f"\n{passed}/{len(checks)} passed")
    return 0 if passed == len(checks) else 1


if __name__ == "__main__":
    sys.exit(main())
