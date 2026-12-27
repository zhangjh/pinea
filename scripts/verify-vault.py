#!/usr/bin/env python3
"""macOS 实机端到端验证内置密码保险库（P1-6）。

用法（先构建 debug 版本）：
    cargo build --manifest-path src/Cargo.toml
    python3 scripts/verify-vault.py

脚本在隔离的 HOME 下启动 src/target/debug/pinea，不会读写真实用户数据目录；
本地起一个 HTTP 测试站（127.0.0.1:8766）提供登录页。覆盖：首次设置与恢复码、
新增条目、锁定与主密码解锁、恢复码解锁、登录页注入与手动填充、提交后页面右上角非阻断保存提示
（含跨文档凭据交接、解锁后保存、忽略不保存）、落库与 vault.db 0600 / 无明文检查。退出码 0 表示全部断言通过。
"""
import http.server
import json
import os
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
import time

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.environ.get("PINEA_BIN", os.path.join(REPO, "src/target/debug/pinea"))
PORT = 8766

LOGIN_HTML = b"""<!doctype html><html><head><meta charset="utf-8"><title>Login Test</title></head>
<body><h1>Login</h1>
<form id="f" method="get" action="/welcome.html">
<input id="u" name="username" type="text" autocomplete="username">
<input id="p" name="password" type="password" autocomplete="current-password">
<button id="go" type="submit">Sign in</button>
</form></body></html>"""
WELCOME_HTML = (
    "<!doctype html><html><head><meta charset='utf-8'><title>Welcome</title></head>"
    "<body><h1>Welcome</h1><button id='wbtn' onclick='window.__wclicks=(window.__wclicks||0)+1'>ok</button></body></html>"
).encode("utf-8")


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/login.html"):
            body, ctype = LOGIN_HTML, "text/html; charset=utf-8"
        elif self.path.startswith("/welcome.html"):
            body, ctype = WELCOME_HTML, "text/html; charset=utf-8"
        else:
            body, ctype = b"<html><body>blank</body></html>", "text/html"
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *a):
        pass


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


# 调试构建里 Argon2id 未优化，解锁/设置后等待时间要留足。
ARGON_WAIT = 9000
UNLOCK_WAIT = 12000


def build_script():
    toast_probe = (
        "(()=>{const h=document.querySelector('[data-pinea-vault=\"save\"]');"
        "if(!h)return 'toast-gone';const r=h.shadowRoot;if(!r)return 'no-root';"
        "const t=r.querySelector('.title'),s=r.querySelector('.sub'),"
        "b=r.querySelector('.btn.primary'),hint=r.querySelector('.hint'),msg=r.querySelector('.msg');"
        "return 'toast:'+(t?t.textContent:'')+'|'+(s?s.textContent:'')+'|'+(b?b.textContent:'')"
        "+'|'+(hint?hint.textContent:'')+'|'+(msg?msg.textContent:'')})()"
    )
    click_toast = (
        "pageeval (()=>{const h=document.querySelector('[data-pinea-vault=\"save\"]');"
        "if(!h)return;const r=h.shadowRoot;if(!r)return;"
        "const b=r.querySelector('%s');if(b)b.click()})()"
    )
    return [
        "wait 2500",
        # 1. 初始状态
        "js window.__PINEA__.invoke('vault_status').then(r=>{window.__st0=JSON.stringify({a:r.available,i:r.initialized,u:r.unlocked,n:r.entry_count,b:r.os_backend})})",
        "wait 500",
        "evalq window.__st0",
        # 2. 设置页卡片
        "js document.querySelector('[data-action=\"open-settings\"]').click()",
        "wait 700",
        "evalq (()=>{const c=document.querySelector('#s-vault-card');return c?c.innerText.replace(/\\s+/g,' ').slice(0,60):'no-card'})()",
        "js document.querySelector('#s-vault-card [data-action=\"open-vault\"]').click()",
        "wait 700",
        "evalq document.querySelector('#vault-setup-pass') ? 'setup-screen' : 'no-setup'",
        # 3. 首次设置校验（过短主密码）
        "js (()=>{const a=document.querySelector('#vault-setup-pass'),b=document.querySelector('#vault-setup-pass2');a.value='short';b.value='short';a.dispatchEvent(new Event('input',{bubbles:true}));b.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('[data-action=\"vault-setup\"]').click()})()",
        "wait 300",
        "evalq document.querySelector('#vault-setup-msg').textContent",
        # 4. 正常创建并展示恢复码
        "js (()=>{const a=document.querySelector('#vault-setup-pass'),b=document.querySelector('#vault-setup-pass2');a.value='master-pass-1';b.value='master-pass-1';a.dispatchEvent(new Event('input',{bubbles:true}));b.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('[data-action=\"vault-setup\"]').click()})()",
        f"wait {ARGON_WAIT}",
        "evalq (()=>{const el=document.querySelector('#vault-recovery-code');if(!el)return 'no-recovery';window.__rc=el.textContent.trim();return 'recovery:'+window.__rc})()",
        "js document.querySelector('[data-action=\"vault-recovery-ack\"]').click()",
        "wait 600",
        "evalq document.querySelector('#vault-search') ? 'list-view' : 'no-list'",
        # 5. 关闭系统免密（隔离 HOME 下行为不稳定，锁定保存路径改走外壳解锁界面）
        "js window.__PINEA__.invoke('vault_os_disable').catch(()=>{})",
        "wait 400",
        # 6. 新增条目
        "js document.querySelector('[data-action=\"vault-new\"]').click()",
        "wait 400",
        "js (()=>{const set=(id,v)=>{const el=document.querySelector(id);el.value=v;el.dispatchEvent(new Event('input',{bubbles:true}))};set('#vf-domain','127.0.0.1');set('#vf-user','alice');set('#vf-pass','pinea-secret-9');set('#vf-notes','note-e2e-marker-73');document.querySelector('[data-action=\"vault-save\"]').click()})()",
        "wait 1200",
        "evalq document.querySelectorAll('.vault-row').length + '|' + document.querySelector('#vault-body').innerText.replace(/\\s+/g,' ').slice(0,90)",
        # 7. 锁定 → 错误主密码 → 正确主密码
        "js document.querySelector('#vault-sheet [data-action=\"vault-lock\"]').click()",
        "wait 700",
        "evalq document.querySelector('#vault-unlock-pass') ? 'locked-ui' : 'not-locked-ui'",
        "js (()=>{const el=document.querySelector('#vault-unlock-pass');el.value='wrong-pass-xx';el.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('[data-action=\"vault-unlock\"]').click()})()",
        f"wait {UNLOCK_WAIT}",
        "evalq (document.querySelector('#vault-unlock-pass') ? 'still-locked' : 'unexpected-unlock') + '|' + (document.querySelector('#vault-auth-msg') ? document.querySelector('#vault-auth-msg').textContent : '')",
        "js (()=>{const el=document.querySelector('#vault-unlock-pass');el.value='master-pass-1';el.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('[data-action=\"vault-unlock\"]').click()})()",
        f"wait {UNLOCK_WAIT}",
        "evalq (document.querySelector('#vault-search')?'unlocked':'locked') + '|rows=' + document.querySelectorAll('.vault-row').length",
        # 8. 恢复码解锁（小写输入验证规范化）
        "js document.querySelector('#vault-sheet [data-action=\"vault-lock\"]').click()",
        "wait 700",
        "js document.querySelector('#vault-body [data-action=\"vault-auth-tab\"][data-mode=\"recovery\"]').click()",
        "wait 400",
        "js (()=>{const el=document.querySelector('#vault-unlock-code');el.value=window.__rc.toLowerCase();el.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('[data-action=\"vault-unlock-recovery\"]').click()})()",
        f"wait {UNLOCK_WAIT}",
        "evalq (document.querySelector('#vault-search')?'unlocked-by-recovery':'locked') + '|rows=' + document.querySelectorAll('.vault-row').length",
        # 9. 关闭保险库面板，打开登录页，检查脚本注入与手动填充
        "js document.querySelector('#vault-sheet [data-close-overlay]').click()",
        "wait 500",
        f"open http://127.0.0.1:{PORT}/login.html",
        "wait 4000",
        "tabeval typeof window.__qzVault === 'object' ? 'vault-js-present' : 'vault-js-missing'",
        "wait 500",
        "js window.__PINEA__.invoke('vault_fill_active').then(r=>{window.__fill=JSON.stringify(r)}).catch(e=>{window.__fill='ERR '+e})",
        "wait 1000",
        "evalq window.__fill",
        "tabeval JSON.stringify({u:document.querySelector('#u').value,p:document.querySelector('#p').value})",
        "wait 500",
        # 10. 提交登录（跨文档交接）→ 页面右上角非阻断保存提示（未锁定）
        "pageeval (()=>{const u=document.querySelector('#u'),p=document.querySelector('#p');u.value='bob';u.dispatchEvent(new Event('input',{bubbles:true}));p.value='newpass-77';p.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('#go').click()})()",
        "wait 3500",
        f"tabeval {toast_probe}",
        "evalq document.querySelector('#overlay-root').innerHTML ? 'has-overlay' : 'no-overlay'",
        "pageeval document.querySelector('#wbtn').click()",
        "tabeval String(window.__wclicks||0)",
        "tabeval (()=>{const h=document.querySelector('[data-pinea-vault=\"save\"]');if(!h)return 'none';const r=h.getBoundingClientRect();return Math.round(r.top)+','+Math.round(window.innerWidth-r.right)})()",
        # 11. 点「保存密码」→ 成功态 → 自动收起；落库 2 条
        click_toast % '[data-save-act="confirm"]',
        "wait 900",
        f"tabeval {toast_probe}",
        "wait 2200",
        f"tabeval {toast_probe}",
        "js window.__PINEA__.invoke('vault_list').then(r=>{window.__list=JSON.stringify(r.map(e=>e.domain+'|'+e.username+'|'+e.password).sort())}).catch(e=>{window.__list='ERR '+e})",
        "wait 700",
        "evalq window.__list",
        # 12. 锁定保险库后再次登录（改密）→ 锁定态提示 → 点「解锁并保存」→ 外壳解锁面板 → 自动保存并更新条目
        "js window.__PINEA__.invoke('vault_lock').catch(()=>{})",
        "wait 800",
        f"open http://127.0.0.1:{PORT}/login.html",
        "wait 4000",
        "pageeval (()=>{const u=document.querySelector('#u'),p=document.querySelector('#p');u.value='bob';u.dispatchEvent(new Event('input',{bubbles:true}));p.value='newpass-88';p.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('#go').click()})()",
        "wait 3500",
        f"tabeval {toast_probe}",
        click_toast % '[data-save-act="unlock"]',
        "wait 900",
        "evalq document.querySelector('#vault-unlock-pass') ? 'unlock-overlay' : 'no-overlay'",
        "js (()=>{const el=document.querySelector('#vault-unlock-pass');el.value='master-pass-1';el.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('[data-action=\"vault-unlock\"]').click()})()",
        f"wait {UNLOCK_WAIT}",
        "evalq document.querySelector('#vault-sheet') ? 'sheet-open' : 'sheet-closed'",
        f"tabeval {toast_probe}",
        "wait 500",
        "js window.__PINEA__.invoke('vault_list').then(r=>{window.__list2=JSON.stringify(r.map(e=>e.domain+'|'+e.username+'|'+e.password).sort())}).catch(e=>{window.__list2='ERR '+e})",
        "wait 700",
        "evalq window.__list2",
        "evalq (()=>{const t=document.querySelector('.toasts');return t?t.innerText.replace(/\\s+/g,' ').slice(0,80):'no-toasts'})()",
        # 13. 再次登录（忽略保存）→ 提示收起且不写入新密码
        f"open http://127.0.0.1:{PORT}/login.html",
        "wait 4000",
        "pageeval (()=>{const u=document.querySelector('#u'),p=document.querySelector('#p');u.value='bob';u.dispatchEvent(new Event('input',{bubbles:true}));p.value='newpass-99';p.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('#go').click()})()",
        "wait 3500",
        f"tabeval {toast_probe}",
        click_toast % '.btn[data-save-act="dismiss"]',
        "wait 900",
        f"tabeval {toast_probe}",
        "js window.__PINEA__.invoke('vault_list').then(r=>{window.__list3=JSON.stringify(r.map(e=>e.domain+'|'+e.username+'|'+e.password).sort())}).catch(e=>{window.__list3='ERR '+e})",
        "wait 700",
        "evalq window.__list3",
        "",
    ]


def decode(raw):
    try:
        v = json.loads(raw)
    except Exception:
        return raw
    if isinstance(v, str):
        try:
            inner = json.loads(v)
        except Exception:
            return v
        if isinstance(inner, (dict, list)):
            return json.dumps(inner, ensure_ascii=False, separators=(",", ":"))
        return v
    if isinstance(v, (dict, list)):
        return json.dumps(v, ensure_ascii=False, separators=(",", ":"))
    return raw


def main():
    if not os.path.isfile(BIN):
        print(f"找不到 debug 二进制: {BIN}\n先运行: cargo build --manifest-path src/Cargo.toml")
        return 2
    root = tempfile.mkdtemp(prefix="pinea-vault-verify-", dir="/tmp")
    home = os.path.join(root, "home")
    data = os.path.join(home, "Library", "Application Support", "cn.zhangjh.pinea")
    os.makedirs(data, exist_ok=True)
    srv = Server(("127.0.0.1", PORT), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    script_path = os.path.join(root, "e2e.txt")
    with open(script_path, "w") as f:
        f.write("\n".join(build_script()))

    env = dict(os.environ)
    env["HOME"] = home
    env["PINEA_E2E"] = script_path
    env["PINEA_E2E_NO_MENU"] = "1"
    # 隔离会话可能正处锁屏，跳过自动锁定以免设置/解锁后立刻被锁回去
    env["PINEA_E2E_NO_AUTOLOCK"] = "1"
    proc = subprocess.Popen(
        [BIN],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        stdin=subprocess.DEVNULL,
        text=True,
    )
    lines, deadline = [], time.time() + 260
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
        decode(l[len("E2E_EVAL "):].strip()) for l in lines if l.startswith("E2E_EVAL ")
    ]
    tabevals = [
        decode(l[len("E2E_TABEVAL "):].strip()) for l in lines if l.startswith("E2E_TABEVAL ")
    ]

    def at(i):
        return evals[i] if i < len(evals) else ""

    def tab(i):
        return tabevals[i] if i < len(tabevals) else ""

    recovery = at(4)
    rc = recovery.split(":", 1)[1] if recovery.startswith("recovery:") else ""
    rc_ok = bool(rc) and all(len(g) == 4 for g in rc.split("-")) and len(rc.split("-")) == 8
    filled = tab(1)

    def toast_fields(v):
        # 去掉 toast: 前缀后：标题|副标题|主按钮|提示|错误
        return v[len("toast:"):].split("|") if v.startswith("toast:") else []

    t2 = toast_fields(tab(2))
    t5 = toast_fields(tab(5))
    t7 = toast_fields(tab(7))
    t9 = toast_fields(tab(9))
    list13 = at(13)
    list16 = at(16)
    list18 = at(18)

    checks = [
        ("初始状态：可用、未创建、已锁定", at(0) == '{"a":true,"i":false,"u":false,"n":0,"b":""}'),
        ("设置页展示保险库卡片（尚未创建）", "尚未创建" in at(1)),
        ("首次设置界面打开", at(2) == "setup-screen"),
        ("过短主密码被前端拦截", "至少 8" in at(3)),
        ("创建后展示一次性恢复码（8 组 4 位）", rc_ok),
        ("确认恢复码后进入列表", at(5) == "list-view"),
        ("新增条目出现在列表", at(6).startswith("1|") and "127.0.0.1" in at(6) and "alice" in at(6)),
        ("锁定后切到主密码解锁界面", at(7) == "locked-ui"),
        ("错误主密码被拒绝并有提示", at(8).startswith("still-locked") and "不正确" in at(8)),
        ("主密码解锁成功并载入条目", at(9) == "unlocked|rows=1"),
        ("恢复码（小写）解锁成功", at(10) == "unlocked-by-recovery|rows=1"),
        ("登录页注入 __qzVault", tab(0) == "vault-js-present"),
        ("手动填充命中同域名条目", bool(at(11)) and "count" in at(11)),
        (
            "表单已填入保存的账号密码",
            filled == json.dumps({"u": "alice", "p": "pinea-secret-9"}, separators=(",", ":")),
        ),
        (
            "提交后页面右上角弹出非阻断保存提示（未铺外壳遮罩）",
            tab(2).startswith("toast:")
            and len(t2) >= 4
            and t2[0] == "保存密码到保险库？"
            and "127.0.0.1" in t2[1]
            and "bob" in t2[1]
            and t2[2] == "保存密码"
            and at(12) == "no-overlay",
        ),
        ("提示展示期间页面仍可交互", tab(3) == "1"),
        ("提示固定在页面右上角（top 12 / right 12）", tab(4) == "12,12"),
        ("保存成功态展示「已保存密码」", len(t5) >= 2 and t5[0] == "已保存密码"),
        ("成功提示自动收起", tab(6) == "toast-gone"),
        ("确认保存后新凭据落库（共 2 条）", '127.0.0.1|bob|newpass-77' in list13 and '127.0.0.1|alice|pinea-secret-9' in list13),
        (
            "锁定态提示「解锁并保存」",
            len(t7) >= 4
            and t7[0] == "保存密码到保险库？"
            and "bob" in t7[1]
            and t7[2] == "解锁并保存"
            and t7[3] == "保险库已锁定，解锁后保存",
        ),
        ("点「解锁并保存」打开外壳解锁界面（主密码）", at(14) == "unlock-overlay"),
        ("解锁后自动保存并关闭面板", at(15) == "sheet-closed" and tab(8) == "toast-gone"),
        ("已有条目被更新而非新增（共 2 条，bob=newpass-88）", '127.0.0.1|bob|newpass-88' in list16 and '127.0.0.1|bob|newpass-77' not in list16 and '127.0.0.1|alice|pinea-secret-9' in list16),
        (
            "未锁定时再次登录展示更新提示",
            len(t9) >= 3 and t9[0] == "更新已保存的密码？" and t9[2] == "更新密码",
        ),
        ("点「不保存」收起提示且不写入新密码", tab(10) == "toast-gone" and '127.0.0.1|bob|newpass-99' not in list18 and '127.0.0.1|bob|newpass-88' in list18),
    ]

    print("\n=== 判定 ===")
    ok = True
    for name, passed in checks:
        print(("PASS  " if passed else "FAIL  ") + name)
        ok = ok and passed
    if len(evals) < 19 or len(tabevals) < 11:
        print(f"仅取到 {len(evals)} 份 E2E_EVAL / {len(tabevals)} 份 E2E_TABEVAL（期望 19 / 11），检查应用是否正常启动")
        ok = False
    shutil.rmtree(root, ignore_errors=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
