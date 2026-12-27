#!/usr/bin/env python3
"""macOS 实机端到端验证广告拦截（脚本守卫 + 原生 WKContentRuleList）。

用法（先构建 debug 版本并启动过一次松针以下载规则缓存）：
    cargo build --manifest-path src/Cargo.toml
    python3 scripts/verify-adblock.py

脚本使用隔离的 HOME 启动 src/target/debug/pinea，不会读写真实用户数据目录；
规则缓存从真实数据目录复制。退出码 0 表示全部断言通过。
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
REAL_RULES = os.path.expanduser(
    "~/Library/Application Support/cn.zhangjh.pinea/adblock"
)
PORT = 8765

TEST_HTML = b"""<!doctype html><html><head><meta charset="utf-8">
<link id="okcss" rel="stylesheet" href="http://127.0.0.1:8765/ok.css" onload="window.__okLoad=1">
<link id="adcss" rel="stylesheet" href="http://127.0.0.2:8765/ad.css" media="print" onload="window.__adLoad=1" onerror="window.__adErr=1">
</head><body>
<div id="adbox" class="ad-banner" style="height:20px">AD</div>
<div id="sitead" class="qz-site-ad">site ad</div>
<div id="promo" class="qz-promo" style="height:20px">Sponsored content</div>
<div id="banner" class="qzconsent" style="width:320px;height:80px;position:fixed;bottom:0;left:0">
<button id="rej" onclick="window.__rejected=(window.__rejected||0)+1">Reject all</button>
</div>
<img id="adimg" src="https://doubleclick.net/pixel.png">
<script>
window.__rejected = 0;
window.__qzAdBlockedRead = false;
try { void window.__qzAdRead; } catch (e) { window.__qzAdBlockedRead = true; }
fetch('https://doubleclick.net/fetch-test')
  .then(()=>{window.__fetch='ok'})
  .catch(e=>{window.__fetch=String(e && e.message)});
window.__collect = () => JSON.stringify({
  guard: !!window.__qzAdblock,
  blocked: window.__qzAdblock && window.__qzAdblock.blocked,
  fetch: window.__fetch,
  adboxDisplay: getComputedStyle(document.getElementById('adbox')).display,
  cssInjected: !!document.getElementById('__qz_adblock_css'),
  okLoad: window.__okLoad||0,
  adLoad: window.__adLoad||0,
  adErr: window.__adErr||0,
  rej: window.__rejected||0,
  bannerDisplay: getComputedStyle(document.getElementById('banner')).display,
  adimgSrc: document.getElementById('adimg').getAttribute('src'),
  siteAdDisplay: getComputedStyle(document.getElementById('sitead')).display,
  promoDisplay: getComputedStyle(document.getElementById('promo')).display,
  procCount: window.__qzAdblock && window.__qzAdblock.procedural,
  scriptletFlag: window.__qzAdBlockedRead === true && window.__qzAdConst === 1,
  res: performance.getEntriesByType('resource').map(e=>e.name)
});
</script></body></html>
"""


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/test.html"):
            body, ctype = TEST_HTML, "text/html; charset=utf-8"
        elif self.path.startswith("/ok.css"):
            body, ctype = b"body{background:rgb(1,2,3)}", "text/css"
        elif self.path.startswith("/ad.css"):
            body, ctype = b"body{background:rgb(9,9,9)}", "text/css"
        else:
            body, ctype = b"<html><body>blank</body></html>", "text/html"
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


def main():
    if sys.platform != "darwin":
        print("此脚本仅支持 macOS（Windows 见 docs/adblock-verify.md 手动步骤）")
        return 2
    if not os.path.isfile(BIN):
        print(f"找不到 debug 二进制: {BIN}\n先运行: cargo build --manifest-path src/Cargo.toml")
        return 2
    for name in ("easylist.txt", "easyprivacy.txt"):
        if not os.path.isfile(os.path.join(REAL_RULES, name)):
            print(
                f"缺少规则缓存 {os.path.join(REAL_RULES, name)}\n"
                "先启动一次松针（npm run dev）等后台下载完成后再跑本脚本"
            )
            return 2

    # 放 /tmp 下，避免长路径超过 Unix socket 限制导致 launch.sock 绑定失败
    root = tempfile.mkdtemp(prefix="pinea-adblock-verify-", dir="/tmp")
    home = os.path.join(root, "home")
    data = os.path.join(home, "Library", "Application Support", "cn.zhangjh.pinea")
    rules = os.path.join(data, "adblock")
    os.makedirs(rules, exist_ok=True)
    for name in os.listdir(REAL_RULES):
        src = os.path.join(REAL_RULES, name)
        if os.path.isfile(src) and not name.endswith(".tmp"):
            shutil.copy2(src, os.path.join(rules, name))
    # 只往隔离缓存追加测试主机 127.0.0.2，用来验证 <link> 原生拦截；
    # 页面主框架走 127.0.0.1，脚本守卫不处理 link，所以命中即原生规则生效。
    with open(os.path.join(rules, "easylist.txt"), "a") as f:
        f.write("\n||127.0.0.2^\n")
    # 站点级规则、procedural 与 scriptlet 的端到端验证（只作用于测试主机）
    with open(os.path.join(rules, "adguard-chinese.txt"), "a") as f:
        f.write("\n127.0.0.1##.qz-site-ad\n")
        f.write("127.0.0.1##.qz-promo:has-text(Sponsored)\n")
        f.write("127.0.0.1##+js(abort-on-property-read, __qzAdRead)\n")
        f.write("127.0.0.1##+js(set-constant, __qzAdConst, 1)\n")
    now = time.time()
    for name in os.listdir(rules):
        path = os.path.join(rules, name)
        if os.path.isfile(path):
            os.utime(path, (now, now))

    srv = Server(("0.0.0.0", PORT), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    script_path = os.path.join(root, "e2e.txt")
    with open(script_path, "w") as f:
        f.write(
            "\n".join(
                [
                    "wait 2500",
                    "newtab",
                    # 首个标签创建时触发原生规则异步编译，此时它没有挂规则；
                    # 编译完成后应被补挂，因此用它验证「已有标签」路径。
                    "open http://127.0.0.1:8765/blank.html",
                    "wait 12000",
                    "pageeval window.location.href='http://127.0.0.1:8765/test.html?first'",
                    "wait 6000",
                    "tabeval window.__collect ? window.__collect() : 'no-collect'",
                    "wait 1200",
                    # 第二个标签走「编译完成后新建标签」路径
                    "newtab",
                    "open http://127.0.0.1:8765/test.html?second",
                    "wait 6000",
                    "tabeval window.__collect ? window.__collect() : 'no-collect'",
                    "wait 1200",
                    # 以下验证设置变更对已开标签即时生效（不刷新当前文档）以及
                    # 后续导航使用更新后的注入脚本（放行快照）。
                    "js window.__PINEA__.invoke('update_settings', {patch:{adblockEnabled:false}})",
                    "wait 1500",
                    "tabeval window.__collect ? window.__collect() : 'no-collect'",
                    "js window.__PINEA__.invoke('update_settings', {patch:{adblockEnabled:true}})",
                    "wait 2000",
                    "tabeval window.__collect ? window.__collect() : 'no-collect'",
                    "js window.__PINEA__.invoke('update_settings', {patch:{adblockAllowlist:['127.0.0.1']}})",
                    "wait 1500",
                    "tabeval window.__collect ? window.__collect() : 'no-collect'",
                    "pageeval window.location.href='http://127.0.0.1:8765/test.html?allow-nav'",
                    "wait 5000",
                    "tabeval window.__collect ? window.__collect() : 'no-collect'",
                    "js window.__PINEA__.invoke('update_settings', {patch:{adblockAllowlist:[]}})",
                    "wait 2000",
                    "tabeval window.__collect ? window.__collect() : 'no-collect'",
                    "pageeval window.location.href='http://127.0.0.1:8765/test.html?on-nav'",
                    "wait 5000",
                    "tabeval window.__collect ? window.__collect() : 'no-collect'",
                    "wait 1000",
                    "",
                ]
            )
        )

    env = dict(os.environ)
    env["HOME"] = home
    env["PINEA_E2E"] = script_path
    env["PINEA_E2E_NO_MENU"] = "1"
    proc = subprocess.Popen(
        [BIN],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        stdin=subprocess.DEVNULL,
        text=True,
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
        shutil.rmtree(root, ignore_errors=True)

    compiled = any(
        "adblock content rule list" in l and (" compiled (" in l or " reused" in l)
        for l in lines
    )
    failed_compile = any("adblock content rule list" in l and "compile failed" in l for l in lines)
    payloads = []
    for line in lines:
        if line.startswith("E2E_TABEVAL "):
            raw = line[len("E2E_TABEVAL "):].strip()
            try:
                payloads.append(json.loads(json.loads(raw)))
            except Exception:
                payloads.append(None)

    def phase_checks(payload):
        return [
            ("脚本守卫已注入", bool(payload and payload.get("guard"))),
            ("fetch 被脚本守卫拒绝", bool(payload and "Blocked by Pinea" in str(payload.get("fetch")))),
            ("广告位被 cosmetic 隐藏", bool(payload and payload.get("adboxDisplay") == "none")),
            ("cosmetic CSS 已注入", bool(payload and payload.get("cssInjected"))),
            ("Cookie 横幅自动点 Reject", bool(payload and payload.get("rej", 0) >= 1)),
            ("站点级 cosmetic 隐藏", bool(payload and payload.get("siteAdDisplay") == "none")),
            ("procedural :has-text 隐藏", bool(payload and payload.get("promoDisplay") == "none" and payload.get("procCount", 0) >= 1)),
            ("scriptlet 注入执行（abort-on-property-read + set-constant）", bool(payload and payload.get("scriptletFlag"))),
            ("原生规则放行对照请求", bool(payload and payload.get("okLoad") == 1)),
            ("原生规则拦截测试请求", bool(payload and payload.get("adLoad") == 0 and payload.get("adErr") == 1)),
            (
                "被拦资源未进入 resource 列表",
                bool(payload and not any("127.0.0.2:8765/ad.css" in u for u in payload.get("res", []))),
            ),
        ]

    def restored(payload):
        """Guard inactive on the loaded page: ads visible, styles removed."""
        return bool(
            payload
            and payload.get("guard") is False
            and payload.get("adboxDisplay") == "block"
            and payload.get("siteAdDisplay") == "block"
            and payload.get("promoDisplay") == "block"
            and not payload.get("cssInjected")
        )

    def rehidden(payload):
        """Guard reactivated on the loaded page without a reload."""
        return bool(
            payload
            and payload.get("guard")
            and payload.get("adboxDisplay") == "none"
            and payload.get("siteAdDisplay") == "none"
            and payload.get("promoDisplay") == "none"
            and payload.get("cssInjected")
        )

    checks = [("规则列表编译成功", compiled and not failed_compile)]
    names = ["编译前已创建的首标签（补挂）", "编译后新建标签"]
    for i, name in enumerate(names):
        p = payloads[i] if i < len(payloads) else None
        for label, passed in phase_checks(p):
            checks.append((f"{name}：{label}", passed))

    def at(i):
        return payloads[i] if i < len(payloads) else None

    checks.append(("关闭开关后当前页即时停用并恢复广告位", restored(at(2))))
    checks.append(("同一标签重新开启后当前页即时恢复隐藏", rehidden(at(3))))
    checks.append(("放行当前站后当前页即时恢复广告位", restored(at(4))))
    checks.append(
        (
            "放行后同标签导航不再注入守卫且原生规则不同步拦截",
            restored(at(5)) and at(5).get("adErr") == 0,
        )
    )
    checks.append(("取消放行后当前页即时恢复隐藏", rehidden(at(6))))
    for label, passed in phase_checks(at(7)):
        checks.append((f"取消放行后同标签导航恢复完整拦截：{label}", passed))

    print("\n=== 判定 ===")
    ok = True
    for name, passed in checks:
        print(("PASS  " if passed else "FAIL  ") + name)
        ok = ok and passed
    if len(payloads) < 8:
        print(f"仅取到 {len(payloads)} 份 E2E_TABEVAL 结果（期望 8），检查应用是否正常启动")
        ok = False
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
