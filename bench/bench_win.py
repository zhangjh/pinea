#!/usr/bin/env python3
"""松针 Pinea Windows 真机资源基准 / Pinea real-machine benchmark (Windows).

与 Linux 机制基准 bench.py、macOS 真机基准 bench_mac.py 同页集、同场景：
  python bench/bench_win.py idle pinea30 pinea-runaway chrome30-max
可选：chrome30-default、chrome-runaway；--write-baseline 把结果并入
bench/baseline.json 的 windows 段。默认无参数跑四项主场景。结果写 BENCH_OUT
（默认 bench/out-win/）下 results.json / meta.json / samples.csv / beacons.log /
各场景日志。

口径：
- 内存 = 进程树 USS（unique set size，psutil memory_full_info().uss，等价于
  私有工作集），单位 MB；同时记录 RSS（工作集含共享页）与 private（提交）
  供参考。WebView2 子进程按「主进程子孙 + 命令行含隔离数据目录的
  msedgewebview2.exe 及其子孙」归属；Chrome 按本次启动进程的子孙归属。
- CPU = psutil cpu_times() user+system 秒差分（100% = 1 核）。
- Pinea 数据目录隔离：子进程 APPDATA / LOCALAPPDATA 分别指向
  bench/out-win/data-<name>/appdata 与 .../localappdata（app_data_dir() 读
  APPDATA，WebView2 profile 走 LOCALAPPDATA 下 cn.zhangjh.pinea/EBWebView）。
- 30 个标签用 127.0.0.1..127.0.0.30 区分源（Windows 路由整个 127.0.0.0/8）。
- 冷恢复计时：外壳 JS 把激活时间戳经 update_settings 写入 SQLite
  （key=search_engine 前缀 __bench_log__），页面加载以 /heavy-loaded beacon 为准。
- 环境依赖：Python 3 + psutil（pip install psutil）。
- 沙箱环境跑分：松针经 WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--no-sandbox 启动
  WebView2，Chrome 带 --no-sandbox（与 Linux bench.py / bench_mac.py 同口径）；
  其余渲染参数（GPU 进程）保持默认。
口径与阈值见 bench/README.md。
"""
import csv, ctypes, json, os, re, shutil, socket, sqlite3, statistics
import subprocess, sys, threading, time, urllib.parse, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import psutil

BENCH_DIR = os.path.dirname(os.path.abspath(__file__))
ROOT = os.environ.get("BENCH_OUT", os.path.join(BENCH_DIR, "out-win"))
os.makedirs(ROOT, exist_ok=True)
PORT = int(os.environ.get("BENCH_PORT", "8931"))
RESULTS = os.path.join(ROOT, "results.json")
BASELINE = os.path.join(BENCH_DIR, "baseline.json")


def _default_pinea_bin():
    for cand in (os.path.join(BENCH_DIR, "..", "src", "target", "release", "pinea.exe"),
                 os.path.join(BENCH_DIR, "..", "target", "release", "pinea.exe")):
        if os.path.exists(cand):
            return os.path.normpath(cand)
    return os.path.normpath(os.path.join(BENCH_DIR, "..", "src", "target", "release", "pinea.exe"))


def _default_chrome_bin():
    for cand in (r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                 r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
                 os.path.expandvars(r"%LOCALAPPDATA%\Google\Chrome\Application\chrome.exe")):
        if os.path.exists(cand):
            return cand
    return r"C:\Program Files\Google\Chrome\Application\chrome.exe"


PINEA_BIN = os.environ.get("PINEA_BIN", _default_pinea_bin())
CHROME_BIN = os.environ.get("CHROME_BIN", _default_chrome_bin())
beacons = []  # (t, path, query dict)
beacon_lock = threading.Lock()
_proc_lock = threading.Lock()
CDP_PORT = None

HEAVY = """<!doctype html><title>heavy-{i}</title><body><h1>heavy {i}</h1><div id=d></div>
<script>
const MB={mb}, keep=[];
for(let k=0;k<MB/4;k++){{const a=new Float64Array(4*1024*1024/8);for(let j=0;j<a.length;j+=512)a[j]=k+j;keep.push(a);}}
let h='';for(let n=0;n<{dom};n++)h+='<div class=x>node '+n+' lorem ipsum dolor sit amet consectetur</div>';
document.getElementById('d').innerHTML=h;
setInterval(()=>{{let s=0;for(let n=0;n<200000;n++)s+=Math.sqrt(n);window.__s=s;}},1000);
fetch('/beacon?i={i}&ev=heavy-loaded&mb='+MB).catch(()=>{{}});
</script>"""

LIGHT = """<!doctype html><title>light-{i}</title><body><h1>light {i}</h1>
<script>const keep=[];for(let k=0;k<1;k++){{const a=new Float64Array(2*1024*1024/8);a.fill(1);keep.push(a);}}
fetch('/beacon?i={i}&ev=light-loaded').catch(()=>{{}});</script>"""

RUNAWAY = """<!doctype html><title>runaway</title><body><h1>runaway</h1><canvas id=c width=900 height=600></canvas><div id=d></div>
<script>
const CAP={cap}, RATE={rate}; // MB total cap, MB/s leak
const keep=[];let leaked=0,nextMark=200;
fetch('/beacon?i=runaway&ev=start').catch(()=>{{}});
setInterval(()=>{{
  if(leaked<CAP){{const mb=RATE/10;const a=new Float64Array(mb*1024*1024/8);
    for(let j=0;j<a.length;j+=512)a[j]=j;keep.push(a);leaked+=mb;
    if(leaked>=nextMark){{fetch('/beacon?i=runaway&ev=leak&mb='+Math.round(leaked)).catch(()=>{{}});nextMark+=200;}}}}
  let s=0;const t0=performance.now();while(performance.now()-t0<12){{s+=Math.sqrt(s+1);}}window.__s=s;
  const d=document.getElementById('d');for(let n=0;n<50;n++){{const e=document.createElement('div');e.textContent='churn '+Date.now()+' '+n;d.appendChild(e);}}
  while(d.childNodes.length>3000)d.removeChild(d.firstChild);
}},100);
const ctx=document.getElementById('c').getContext('2d');let f=0;
(function anim(){{f++;for(let n=0;n<300;n++){{ctx.fillStyle='hsl('+((f+n)%360)+',70%,50%)';ctx.fillRect((n*37+f*3)%900,(n*53+f*2)%600,60,40);}}
  let s=0;const t0=performance.now();while(performance.now()-t0<6){{s+=Math.sqrt(s+1);}}
  requestAnimationFrame(anim);}})();
</script>"""


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = dict(urllib.parse.parse_qsl(u.query))
        if u.path in ("/beacon", "/log"):
            with beacon_lock:
                beacons.append((time.time(), u.path, q))
                with open(os.path.join(ROOT, "beacons.log"), "a") as f:
                    f.write(f"{time.time():.3f} {u.path} {json.dumps(q)}\n")
            body = b"ok"
        elif u.path == "/heavy":
            body = HEAVY.format(i=q.get("i", "0"), mb=q.get("mb", "32"),
                                dom=q.get("dom", "3000")).encode()
        elif u.path == "/light":
            body = LIGHT.format(i=q.get("i", "0")).encode()
        elif u.path == "/runaway":
            body = RUNAWAY.format(cap=q.get("cap", "900"), rate=q.get("rate", "25")).encode()
        else:
            body = b"<title>root</title>ok"
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def start_server():
    srv = ThreadingHTTPServer(("0.0.0.0", PORT), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv


# ---------- Windows process accounting ----------
# psutil.process_iter 首次调用在 Windows 上会枚举/查询全部进程（实测 5-7s，
# 期间 E2E 脚本继续执行会让阶段采样错位），因此进程列表改用 Toolhelp32
# 快照（毫秒级）；仅对归属到的少量 pid 用 psutil 取内存/CPU/命令行。
import ctypes
from ctypes import wintypes

_k32 = ctypes.WinDLL("kernel32", use_last_error=True)
_k32.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
_k32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
_k32.Process32FirstW.argtypes = [wintypes.HANDLE, ctypes.c_void_p]
_k32.Process32FirstW.restype = wintypes.BOOL
_k32.Process32NextW.argtypes = [wintypes.HANDLE, ctypes.c_void_p]
_k32.Process32NextW.restype = wintypes.BOOL
_k32.CloseHandle.argtypes = [wintypes.HANDLE]
_k32.CloseHandle.restype = wintypes.BOOL


class _PROCESSENTRY32W(ctypes.Structure):
    _fields_ = [
        ("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD),
        ("th32ProcessID", wintypes.DWORD), ("th32DefaultHeapID", ctypes.c_void_p),
        ("th32ModuleID", wintypes.DWORD), ("cntThreads", wintypes.DWORD),
        ("th32ParentProcessID", wintypes.DWORD), ("pcPriClassBase", ctypes.c_long),
        ("dwFlags", wintypes.DWORD), ("szExeFile", wintypes.WCHAR * 260),
    ]


def _all_procs():
    """pid -> {ppid, name} from a Toolhelp32 snapshot (fast, ms-level)."""
    out = {}
    snap = _k32.CreateToolhelp32Snapshot(0x2, 0)  # TH32CS_SNAPPROCESS
    if not snap or snap == (1 << 64) - 1:  # INVALID_HANDLE_VALUE
        return out
    try:
        e = _PROCESSENTRY32W()
        e.dwSize = ctypes.sizeof(_PROCESSENTRY32W)
        ok = _k32.Process32FirstW(snap, ctypes.byref(e))
        while ok:
            pid = int(e.th32ProcessID)
            if pid > 4:
                out[pid] = {"pid": pid, "ppid": int(e.th32ParentProcessID),
                            "name": e.szExeFile}
            ok = _k32.Process32NextW(snap, ctypes.byref(e))
    finally:
        _k32.CloseHandle(snap)
    return out


def _descendants(root, procs):
    kids = {}
    for pid, info in procs.items():
        kids.setdefault(info.get("ppid"), []).append(pid)
    seen, stack = set(), [root]
    while stack:
        pid = stack.pop()
        if pid in seen or pid not in procs:
            continue
        seen.add(pid)
        stack.extend(kids.get(pid, []))
    return seen


def _webview_marker_pids(marker):
    """msedgewebview2.exe whose command line contains the isolated data dir."""
    roots = set()
    for pid, info in _all_procs().items():
        if (info.get("name") or "").lower() != "msedgewebview2.exe":
            continue
        try:
            cmd = " ".join(psutil.Process(pid).cmdline()).lower()
            if marker in cmd:
                roots.add(pid)
        except (psutil.NoSuchProcess, psutil.ZombieProcess, psutil.AccessDenied):
            pass
    return roots


def _role(pid, main_pid, name, cmd):
    if pid == main_pid:
        return "main"
    low = (name or "").lower()
    if low == "pinea.exe":
        return "main"
    c = " ".join(cmd or [])
    if "--type=renderer" in c:
        return "renderer"
    if "--type=gpu-process" in c:
        return "gpu"
    if "--type=utility" in c:
        return "utility"
    if "--type=crashpad-handler" in c:
        return "crashpad"
    if low == "msedgewebview2.exe":
        return "webview_browser"
    if low == "chrome.exe":
        return "chrome_browser"
    return "other"


def _proc_stats(pid):
    try:
        p = psutil.Process(pid)
        with p.oneshot():
            mi = p.memory_full_info()
            ct = p.cpu_times()
            create = p.create_time()
            name = p.name()
            try:
                cmd = p.cmdline()
            except (psutil.AccessDenied, psutil.ZombieProcess):
                cmd = []
        uss = getattr(mi, "uss", None)
        private = getattr(mi, "private", 0) or 0
        if uss is None or uss <= 0:
            uss = private
        return {"name": name, "cmd": cmd, "create": create,
                "uss": int(uss), "rss": int(mi.rss), "private": int(private),
                "cpu_s": float(ct.user) + float(ct.system)}
    except (psutil.NoSuchProcess, psutil.ZombieProcess, psutil.AccessDenied):
        return None


def sample(label, kind, main_pid=None, marker=None, log=True, csv_path=None):
    """Sample USS / RSS / CPU for Pinea (kind='pinea') or Chrome (kind='chrome')."""
    t_sample = time.time()
    with _proc_lock:
        procs = _all_procs()
        picked = set()
        if main_pid in procs:
            picked |= _descendants(main_pid, procs)
        if kind == "pinea" and marker:
            for root in _webview_marker_pids(marker):
                if root in procs:
                    picked |= _descendants(root, procs)
                picked.add(root)
    total_uss = total_rss = total_priv = 0
    total_cpu = 0.0
    detail = []
    for pid in sorted(picked):
        st = _proc_stats(pid)
        if not st:
            continue
        total_uss += st["uss"]
        total_rss += st["rss"]
        total_priv += st["private"]
        total_cpu += st["cpu_s"]
        detail.append({
            "pid": pid, "name": st["name"][:48],
            "role": _role(pid, main_pid, st["name"], st["cmd"]),
            "uss_mb": round(st["uss"] / 1048576, 2),
            "rss_mb": round(st["rss"] / 1048576, 2),
            "cpu_ms": round(st["cpu_s"] * 1000, 1),
            "start": st["create"],
        })
    detail.sort(key=lambda d: -d["uss_mb"])
    s = {
        "t": round(t_sample, 3), "label": label,
        "uss_mb": round(total_uss / 1048576, 1),
        "rss_mb": round(total_rss / 1048576, 1),
        "private_mb": round(total_priv / 1048576, 1),
        "procs": len(detail), "cpu_s": round(total_cpu, 3), "detail": detail,
    }
    with open(csv_path or os.path.join(ROOT, "samples.csv"), "a", newline="") as f:
        csv.writer(f).writerow([s["t"], label, s["uss_mb"], s["rss_mb"],
                                s["private_mb"], s["procs"], s["cpu_s"]])
    if log:
        top = [(d["uss_mb"], d["pid"], d["name"], d["role"]) for d in detail[:3]]
        print(f"[{label}] USS={s['uss_mb']}MB RSS={s['rss_mb']}MB "
              f"procs={len(detail)} top={top}", flush=True)
    return s


def cpu_pct(a, b):
    dt = b["t"] - a["t"]
    if dt <= 0:
        return None
    return round((b["cpu_s"] - a["cpu_s"]) / dt * 100, 2)


def save_result(key, data):
    allr = {}
    if os.path.exists(RESULTS):
        try:
            allr = json.load(open(RESULTS))
        except Exception:
            pass
    allr[key] = data
    json.dump(allr, open(RESULTS, "w"), indent=1, ensure_ascii=False)
    print(f"== saved {key} ==", flush=True)


def wait_beacons(ev, count, timeout=120, extra=None):
    t0 = time.time()
    while time.time() - t0 < timeout:
        with beacon_lock:
            n = sum(1 for _, _, q in beacons
                    if q.get("ev") == ev and (extra is None or extra(q)))
        if n >= count:
            return n, round(time.time() - t0, 1)
        time.sleep(0.2)
    return n, round(time.time() - t0, 1)


def beacon_count(ev):
    with beacon_lock:
        return sum(1 for _, _, q in beacons if q.get("ev") == ev)


# ---------- Pinea ----------
def prepare_pinea_dirs(name, settings):
    base = os.path.join(ROOT, f"data-{name}")
    shutil.rmtree(base, ignore_errors=True)
    appdata = os.path.join(base, "appdata")
    localappdata = os.path.join(base, "localappdata")
    d = os.path.join(appdata, "cn.zhangjh.pinea")
    os.makedirs(d, exist_ok=True)
    os.makedirs(localappdata, exist_ok=True)
    db = os.path.join(d, "pinea.db")
    conn = sqlite3.connect(db)
    conn.execute("CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    for k, v in settings.items():
        conn.execute("INSERT OR REPLACE INTO settings VALUES (?,?)", (k, str(v)))
    conn.commit()
    conn.close()
    return {"base": base, "appdata": appdata, "localappdata": localappdata, "db": db}


def check_pinea_clean():
    left = [pid for pid, info in _all_procs().items()
            if (info.get("name") or "").lower() == "pinea.exe"]
    if left:
        raise RuntimeError("检测到已在运行的松针进程，请先完全退出松针再跑基准: "
                           + ", ".join(str(x) for x in left[:5]))


def kill_tree(pid):
    try:
        parent = psutil.Process(pid)
    except psutil.NoSuchProcess:
        return
    try:
        kids = parent.children(recursive=True)
    except psutil.NoSuchProcess:
        kids = []
    for p in kids:
        try:
            p.terminate()
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            pass
    try:
        parent.terminate()
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        pass
    _, alive = psutil.wait_procs(kids + [parent], timeout=6)
    for p in alive:
        try:
            p.kill()
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            pass


def kill_marked_webviews(marker):
    """Kill leftover msedgewebview2 processes bound to the isolated data dir."""
    for pid in _webview_marker_pids(marker):
        try:
            psutil.Process(pid).kill()
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            pass


def run_pinea(name, script_lines, settings, phases):
    """Run one Pinea E2E scenario; phases = labels for successive E2E_SUMMARY."""
    check_pinea_clean()
    dirs = prepare_pinea_dirs(name, settings)
    marker = os.path.join(dirs["base"]).lower()
    script = os.path.join(ROOT, f"e2e-{name}.txt")
    open(script, "w", encoding="utf-8").write("\n".join(script_lines) + "\n")
    log = open(os.path.join(ROOT, f"pinea-{name}.log"), "w", encoding="utf-8",
               errors="replace")
    env = dict(os.environ)
    env["APPDATA"] = dirs["appdata"]
    env["LOCALAPPDATA"] = dirs["localappdata"]
    env["PINEA_E2E"] = script
    # 嵌套沙箱里 WebView2 子进程的 Chromium 沙箱无法启动（controller 创建
    # 回调永不返回），与 bench.py / bench_mac.py 的 Chrome --no-sandbox 同口径。
    env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = "--no-sandbox"
    t_launch = time.time()
    proc = subprocess.Popen([PINEA_BIN], env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                            text=True, encoding="utf-8", errors="replace")
    main_pid = proc.pid
    stop_tick = threading.Event()
    ticks = []

    def ticker():
        while not stop_tick.wait(10):
            if proc.poll() is None:
                try:
                    ticks.append(sample(f"{name}:tick", "pinea", main_pid, marker, log=False))
                except Exception:
                    pass

    threading.Thread(target=ticker, daemon=True).start()
    samples, lines = {}, []
    pending = list(phases)
    deadline = time.time() + 1800
    for line in proc.stdout:
        line = line.rstrip()
        log.write(line + "\n")
        log.flush()
        lines.append((round(time.time(), 3), line))
        if "E2E_SUMMARY" in line or "E2E_DONE" in line or "E2E open error" in line:
            print(f"  {line[:200]}", flush=True)
        if "E2E_SUMMARY" in line and pending:
            label = pending.pop(0)
            samples[label] = sample(f"{name}:{label}", "pinea", main_pid, marker)
        if "E2E_DONE" in line:
            break
        if time.time() > deadline:
            print("  deadline hit", flush=True)
            break
    stop_tick.set()
    time.sleep(1.5)
    if proc.poll() is None:
        samples["final"] = sample(f"{name}:final", "pinea", main_pid, marker)
    kill_tree(main_pid)
    try:
        proc.wait(timeout=8)
    except Exception:
        try:
            proc.kill()
        except Exception:
            pass
    kill_marked_webviews(marker)
    t0 = time.time()
    while time.time() - t0 < 15 and _webview_marker_pids(marker):
        time.sleep(0.5)
        kill_marked_webviews(marker)
    log.close()
    samples["ticks"] = [{"t": t["t"], "uss_mb": t["uss_mb"], "procs": t["procs"]}
                        for t in ticks]
    return {"samples": samples, "lines": lines, "main_pid": main_pid,
            "t_launch": round(t_launch, 3), "dirs": dirs}


def summaries_of(lines):
    return [l for _, l in lines if "E2E_SUMMARY" in l]


def parse_summaries(lines):
    out = []
    for line in lines:
        m = dict(re.findall(r"(loaded|live|warm|cold|archived|total_mb|cap)=(\d+)", line))
        if m:
            out.append({k: int(v) for k, v in m.items()})
    return out


def restore_latencies(db, since):
    """Read the restore log the shell JS writes into settings.search_engine."""
    log = None
    try:
        conn = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
        row = conn.execute(
            "SELECT value FROM settings WHERE key='search_engine'").fetchone()
        conn.close()
        if row and row[0].startswith("__bench_log__:"):
            log = json.loads(row[0].split(":", 1)[1])
    except Exception as e:
        print(f"  restore log unreadable: {e}", flush=True)
    if not log:
        return [], []
    with beacon_lock:
        new = list(beacons[since:])
    lats, detail = [], []
    for ev in log:
        if ev.get("ev") != "one":
            continue
        t0 = ev["t"] / 1000.0
        i = urllib.parse.parse_qs(urllib.parse.urlparse(ev.get("url", "")).query).get("i", [None])[0]
        hit = None
        for tb, path, q in new:
            if (path == "/beacon" and q.get("ev") == "heavy-loaded"
                    and q.get("i") == i and tb >= t0 - 0.05):
                hit = tb
                break
        lat = round(hit - t0, 2) if hit is not None else None
        if lat is not None:
            lats.append(lat)
        detail.append({"i": i, "url": ev.get("url"), "activated_ms": ev["t"],
                       "latency_s": lat})
    return lats, detail


def _idle_cpu_breakdown(samples, main_pid):
    """Attribute CPU between baseline / +30s / +60s samples to Pinea roles."""
    a, m, b = samples["baseline"], samples["idle30"], samples["idle60"]
    dt = b["t"] - a["t"]
    # 外壳 UI 渲染进程：最早创建的 renderer（与 macOS 脚本取最早 WebContent 同思路）。
    rends = [d for d in b["detail"] if d["role"] == "renderer"]
    shell_pid = min(rends, key=lambda d: (d["start"], d["pid"]))["pid"] if rends else None
    amap = {d["pid"]: d for d in a["detail"]}
    bmap = {d["pid"]: d for d in b["detail"]}
    groups = {"main": 0.0, "shell_ui": 0.0, "webview_browser": 0.0,
              "other_renderers": 0.0, "gpu_utility": 0.0}
    per = []
    for pid, d in bmap.items():
        prev = amap.get(pid, {}).get("cpu_ms", 0.0)
        dms = d["cpu_ms"] - prev
        pct = round(dms / 1000 / dt * 100, 2) if dt > 0 else 0.0
        if pid == main_pid:
            g = "main"
        elif pid == shell_pid:
            g = "shell_ui"
        elif d["role"] == "webview_browser":
            g = "webview_browser"
        elif d["role"] == "renderer":
            g = "other_renderers"
        else:
            g = "gpu_utility"
        groups[g] += pct
        per.append({"pid": pid, "name": d["name"], "role": g,
                    "cpu_ms_delta": round(dms, 1), "cpu_pct": pct})
    per.sort(key=lambda d: -d["cpu_pct"])
    return {
        "window_s": round(dt, 1),
        "total_pct": cpu_pct(a, b),
        "total_pct_30s": cpu_pct(a, m),
        "main_pct": round(groups["main"], 2),
        "shell_ui_pct": round(groups["shell_ui"], 2),
        "webview_browser_pct": round(groups["webview_browser"], 2),
        "other_renderers_pct": round(groups["other_renderers"], 2),
        "gpu_utility_pct": round(groups["gpu_utility"], 2),
        "per_proc": per,
    }


def scenario_idle():
    lines = ["wait 6000", "summary", "wait 30000", "summary", "wait 30000", "summary"]
    r = run_pinea("idle", lines, {}, ["baseline", "idle30", "idle60"])
    samples = r["samples"]
    main_pid = r["main_pid"]
    a, m, b = samples["baseline"], samples["idle30"], samples["idle60"]
    idle_cpu = _idle_cpu_breakdown(samples, main_pid)
    print(f"  idle CPU: total={idle_cpu['total_pct']}% main={idle_cpu['main_pct']}% "
          f"shell_ui={idle_cpu['shell_ui_pct']}% browser={idle_cpu['webview_browser_pct']}% "
          f"renderers={idle_cpu['other_renderers_pct']}% gpu_util={idle_cpu['gpu_utility_pct']}% "
          f"over {idle_cpu['window_s']}s", flush=True)
    save_result("idle", {
        "samples": samples, "summaries": summaries_of(r["lines"]),
        "main_pid": main_pid, "idle_cpu": idle_cpu,
        "baseline_uss_mb": a["uss_mb"], "idle60_uss_mb": b["uss_mb"],
        "launch_wall_ts": r["t_launch"],
    })


ATTACH_DIR = os.path.join(ROOT, "attach")


def _pinea_root_pids():
    """Running pinea.exe roots (exclude nested pinea.exe children, if any)."""
    procs = _all_procs()
    roots = []
    for pid, info in procs.items():
        if (info.get("name") or "").lower() != "pinea.exe":
            continue
        parent = procs.get(info.get("ppid")) or {}
        if (parent.get("name") or "").lower() == "pinea.exe":
            continue
        roots.append(pid)
    return roots, procs


def _session_of(pid):
    sid = ctypes.c_ulong(0)
    if ctypes.windll.kernel32.ProcessIdToSessionId(pid, ctypes.byref(sid)):
        return sid.value
    return None


def scenario_idle_attach():
    """读采样用户自己在真实交互式桌面启动的松针（不启动、不杀进程），
    口径与 scenario_idle 相同：静置 5s 后取 baseline / +30s / +60s 三点。
    用于复核带 --no-sandbox 的自动化会话是否污染了闲置 CPU 数字。"""
    roots, procs = _pinea_root_pids()
    if len(roots) != 1:
        print(f"idle-attach 需要恰好 1 个正在运行的 pinea.exe，当前 {len(roots)} 个: "
              f"{roots}；请只保留要测的松针窗口后重试", flush=True)
        return
    main_pid = roots[0]
    parent = procs.get(procs[main_pid]["ppid"]) or {}
    os.makedirs(ATTACH_DIR, exist_ok=True)
    csv_path = os.path.join(ATTACH_DIR, "samples.csv")
    meta = env_meta()
    p = psutil.Process(main_pid)
    print(f"attach pinea pid={main_pid} ppid={procs[main_pid]['ppid']} "
          f"parent={parent.get('name')!r} session={_session_of(main_pid)} "
          f"started={time.strftime('%H:%M:%S', time.localtime(p.create_time()))} "
          f"power={meta['power_state']}", flush=True)
    print("请保持松针窗口打开、不要操作，采集约 60 秒…", flush=True)
    time.sleep(5)
    samples = {}
    for label, wait_s in (("baseline", 0), ("idle30", 30), ("idle60", 30)):
        if wait_s:
            time.sleep(wait_s)
        samples[label] = sample(label, "pinea", main_pid, None, csv_path=csv_path)
    idle_cpu = _idle_cpu_breakdown(samples, main_pid)
    print(f"  idle CPU: total={idle_cpu['total_pct']}% main={idle_cpu['main_pct']}% "
          f"shell_ui={idle_cpu['shell_ui_pct']}% browser={idle_cpu['webview_browser_pct']}% "
          f"renderers={idle_cpu['other_renderers_pct']}% gpu_util={idle_cpu['gpu_utility_pct']}% "
          f"over {idle_cpu['window_s']}s", flush=True)
    for d in idle_cpu["per_proc"]:
        print(f"    {d['role']:<16} pid={d['pid']} {d['name']:<18} "
              f"{d['cpu_pct']}% ({d['cpu_ms_delta']}ms)", flush=True)
    out = {
        "main_pid": main_pid, "parent": parent.get("name"),
        "session": _session_of(main_pid),
        "power_state": meta.get("power_state"), "machine": meta.get("machine"),
        "engines": meta.get("engines"),
        "attached_at": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "samples": samples, "idle_cpu": idle_cpu,
    }
    path = os.path.join(ATTACH_DIR, f"idle-attach-{time.strftime('%Y%m%d-%H%M%S')}.json")
    json.dump(out, open(path, "w", encoding="utf-8"), indent=1, ensure_ascii=False)
    print(f"  saved {path}", flush=True)


def scenario_pinea30():
    lines = ["wait 6000", "summary"]
    for i in range(1, 31):
        lines.append(f"open http://127.0.0.{i}:{PORT}/heavy?i={i}&mb=32&dom=3000")
        lines.append("wait 800")
    lines += ["wait 25000", "summary", "wait 150000", "summary"]
    js = ("js (async()=>{const inv=window.__PINEA__.invoke;const lg=[];"
          "const put=async(ev,extra)=>{lg.push(Object.assign({ev,t:Date.now()},extra||{}));"
          "await inv('update_settings',{patch:{searchEngine:'__bench_log__:'+JSON.stringify(lg)}});};"
          "const snap=await inv('get_snapshot',{});"
          "const nodes=snap.groups.flatMap(g=>g.nodes).filter(n=>n.state==='cold');"
          "await put('start',{n:nodes.length});"
          "for(const n of nodes){await put('one',{url:n.url});"
          "await inv('activate_tab',{id:n.id});"
          "await new Promise(r=>setTimeout(r,2500));}"
          "await put('done');})()")
    lines += [js, "wait 90000", "summary"]
    since = len(beacons)
    r = run_pinea("pinea30", lines, {"loaded_cap": 7, "warm_min": 1, "cold_min": 2},
                  ["baseline", "opened30", "idle150", "after-restore"])
    lats, detail = restore_latencies(r["dirs"]["db"], since)
    samples = r["samples"]
    p50 = round(statistics.median(lats), 2) if lats else None
    print(f"  cold restore measured n={len(lats)} p50={p50}s lats={lats}", flush=True)
    save_result("pinea30", {
        "samples": samples, "summaries": summaries_of(r["lines"]),
        "restore_latency_s": lats, "restore_detail": detail, "restore_p50_s": p50,
        "main_pid": r["main_pid"], "launch_wall_ts": r["t_launch"],
    })


def scenario_pinea_runaway():
    lines = ["wait 6000", "summary",
             f"open http://127.0.0.1:{PORT}/runaway?cap=900&rate=25"]
    for i in range(1, 11):
        lines.append(f"open http://127.0.0.{i + 1}:{PORT}/light?i={i}")
        lines.append("wait 500")
    act = ("js (async()=>{const inv=window.__PINEA__.invoke;const snap=await inv('get_snapshot',{});"
           "const n=snap.groups.flatMap(g=>g.nodes).find(n=>n.url.includes('runaway'));"
           "await inv('activate_tab',{id:n.id});})()")
    hide = ("js (async()=>{const inv=window.__PINEA__.invoke;const snap=await inv('get_snapshot',{});"
            "const n=snap.groups.flatMap(g=>g.nodes).find(n=>n.url.includes('light'));"
            "await inv('activate_tab',{id:n.id});})()")
    lines += [act, "wait 70000", "summary", hide, "wait 200000", "summary"]
    r = run_pinea("pinea-runaway", lines, {"loaded_cap": 7, "warm_min": 1, "cold_min": 2},
                  ["baseline", "fg70", "hidden200"])
    save_result("pinea-runaway", {
        "samples": r["samples"], "summaries": summaries_of(r["lines"]),
        "main_pid": r["main_pid"], "launch_wall_ts": r["t_launch"],
    })


# ---------- Chrome ----------
def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def check_chrome_clean():
    left = [pid for pid, info in _all_procs().items()
            if (info.get("name") or "").lower() == "chrome.exe"]
    if left:
        raise RuntimeError("检测到已在运行的 Google Chrome，请先完全退出 Chrome 再跑 chrome 场景: "
                           f"{len(left)} 个进程（首个 PID {left[0]}）")


def chrome_launch(name, prefs_extra):
    global CDP_PORT
    check_chrome_clean()
    if not os.path.exists(CHROME_BIN):
        raise RuntimeError(f"找不到 Chrome: {CHROME_BIN}")
    datadir = os.path.join(ROOT, f"data-{name}")
    shutil.rmtree(datadir, ignore_errors=True)
    prof = os.path.join(datadir, "Default")
    os.makedirs(prof)
    prefs = {"session": {"restore_on_startup": 5},
             "profile": {"exit_type": "Normal", "exited_cleanly": True},
             "browser": {"check_default_browser": False}}
    prefs.update(prefs_extra)
    json.dump(prefs, open(os.path.join(prof, "Preferences"), "w"))
    if "performance_tuning" in prefs_extra:
        # performance_tuning.* 属于 Local State（不是 profile Preferences）。
        json.dump({"performance_tuning": prefs_extra["performance_tuning"]},
                  open(os.path.join(datadir, "Local State"), "w"))
    CDP_PORT = free_port()
    env = dict(os.environ)
    env.pop("PINEA_E2E", None)
    logpath = os.path.join(ROOT, f"chrome-{name}.log")
    log = open(logpath, "w")
    proc = subprocess.Popen(
        [CHROME_BIN, "--no-sandbox", "--no-first-run", "--no-default-browser-check",
         "--disable-extensions", f"--user-data-dir={datadir}",
         f"--remote-debugging-port={CDP_PORT}", "--window-size=1440,900",
         "--window-position=40,40", "about:blank"],
        env=env, stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
    t0 = time.time()
    while time.time() - t0 < 40:
        if proc.poll() is not None:
            log.close()
            tail = "".join(open(logpath, errors="replace").readlines()[-8:])
            raise RuntimeError(f"Chrome 提前退出 rc={proc.returncode}: {tail}")
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{CDP_PORT}/json/version", timeout=2).read()
            return proc, datadir
        except Exception:
            time.sleep(0.5)
    raise RuntimeError(f"Chrome CDP 端口 {CDP_PORT} 等待超时")


def cdp_req(path, method="GET", timeout=15):
    req = urllib.request.Request(f"http://127.0.0.1:{CDP_PORT}{path}", method=method)
    return json.load(urllib.request.urlopen(req, timeout=timeout))


def cdp_new(url):
    return cdp_req("/json/new?" + urllib.parse.quote(url, safe=""), method="PUT")


def cdp_list():
    return cdp_req("/json/list")


def cdp_activate(tid):
    urllib.request.urlopen(f"http://127.0.0.1:{CDP_PORT}/json/activate/{tid}", timeout=10).read()


def chrome_kill(proc, datadir=None):
    kill_tree(proc.pid)
    t0 = time.time()
    while time.time() - t0 < 12:
        left = [pid for pid, info in _all_procs().items()
                if (info.get("name") or "").lower() == "chrome.exe"]
        if not left:
            return
        time.sleep(0.5)
    # 兜底：只强杀命令行含本次隔离数据目录的 Chrome 进程。
    if datadir:
        marker = os.path.abspath(datadir).lower()
        for pid, info in _all_procs().items():
            if (info.get("name") or "").lower() != "chrome.exe":
                continue
            try:
                if marker in " ".join(psutil.Process(pid).cmdline()).lower():
                    psutil.Process(pid).kill()
            except (psutil.NoSuchProcess, psutil.AccessDenied, psutil.ZombieProcess):
                pass
    time.sleep(1)


def scenario_chrome30(name, prefs_extra):
    proc, datadir = chrome_launch(name, prefs_extra)
    result = {}
    try:
        samples = {}
        time.sleep(6)
        samples["baseline"] = sample(f"{name}:baseline", "chrome", main_pid=proc.pid)
        before_beacons = beacon_count("heavy-loaded")
        ids = []
        for i in range(1, 31):
            t = cdp_new(f"http://127.0.0.{i}:{PORT}/heavy?i={i}&mb=32&dom=3000")
            ids.append(t["id"])
            time.sleep(0.8)
        _, dt_load = wait_beacons("heavy-loaded", before_beacons + 30, timeout=180)
        print(f"  chrome heavy-loaded beacons={beacon_count('heavy-loaded') - before_beacons}/30 in {dt_load}s",
              flush=True)
        time.sleep(25)
        samples["opened30"] = sample(f"{name}:opened30", "chrome", main_pid=proc.pid)
        print(f"  tabs listed: {len([t for t in cdp_list() if t['type'] == 'page'])}", flush=True)
        idle_steps = int(os.environ.get("IDLE_STEPS", "5"))
        for k in range(idle_steps):
            time.sleep(30)
            samples[f"idle{(k + 1) * 30}"] = sample(
                f"{name}:idle{(k + 1) * 30}", "chrome", main_pid=proc.pid)
        tabs = [t for t in cdp_list() if t["type"] == "page"]
        print(f"  after idle tabs={len(tabs)} titles={[t['title'] for t in tabs][:5]}", flush=True)
        restore = []
        for tid in ids:
            before = beacon_count("heavy-loaded")
            t0 = time.time()
            cdp_activate(tid)
            _, _ = wait_beacons("heavy-loaded", before + 1, timeout=8)
            inc = beacon_count("heavy-loaded") > before
            restore.append(round(time.time() - t0, 2) if inc else None)
        samples["after-restore"] = sample(f"{name}:after-restore", "chrome", main_pid=proc.pid)
        ok = [x for x in restore if x is not None]
        p50 = round(statistics.median(ok), 2) if ok else None
        print(f"  chrome restore n={len(ok)}/30 p50={p50}s", flush=True)
        pref_after = {}
        try:
            p = json.load(open(os.path.join(datadir, "Local State")))
            pref_after = p.get("performance_tuning", {})
        except Exception as e:
            pref_after = {"err": str(e)}
        result = {
            "samples": samples, "pref_performance_tuning": pref_after,
            "tabs_after_idle": len(tabs),
            "restore_latency_s": restore, "restore_p50_s": p50,
        }
    finally:
        chrome_kill(proc, datadir)
    save_result(name, result)


def scenario_chrome_runaway():
    prefs = {"performance_tuning": {"high_efficiency_mode":
             {"state": 2, "aggressiveness": 2, "time_before_discard_in_minutes": 2}}}
    proc, datadir = chrome_launch("chrome-runaway", prefs)
    try:
        samples = {}
        time.sleep(6)
        samples["baseline"] = sample("chrome-runaway:baseline", "chrome", main_pid=proc.pid)
        rw = cdp_new(f"http://127.0.0.1:{PORT}/runaway?cap=900&rate=25")
        light_ids = []
        for i in range(1, 11):
            t = cdp_new(f"http://127.0.0.{i + 1}:{PORT}/light?i={i}")
            light_ids.append(t["id"])
            time.sleep(0.5)
        cdp_activate(rw["id"])
        for k in range(7):
            time.sleep(10)
            samples[f"fg{(k + 1) * 10}"] = sample(f"chrome-runaway:fg{(k + 1) * 10}", "chrome", main_pid=proc.pid)
        cdp_activate(light_ids[0])
        print("  runaway hidden", flush=True)
        for k in range(10):
            time.sleep(20)
            samples[f"hidden{(k + 1) * 20}"] = sample(f"chrome-runaway:hidden{(k + 1) * 20}", "chrome", main_pid=proc.pid)
        tabs = [t for t in cdp_list() if t["type"] == "page"]
        save_result("chrome-runaway", {"samples": samples, "tabs": len(tabs)})
    finally:
        chrome_kill(proc, datadir)


# ---------- thresholds ----------
import re


def check_results(results):
    """Windows thresholds mirror bench/README.md (USS 口径); returns [(ok, message)]."""
    checks = []

    def add(ok, msg):
        checks.append((bool(ok), msg))

    idle = results.get("idle")
    if idle and idle.get("idle_cpu"):
        ic = idle["idle_cpu"]
        add(ic["total_pct"] is not None and ic["total_pct"] < 5.0,
            f"idle total CPU {ic['total_pct']}% < 5% of one core over {ic['window_s']}s")
        add(ic["main_pct"] < 1.0,
            f"idle shell main-process CPU {ic['main_pct']}% < 1%")

    p30 = results.get("pinea30")
    if p30:
        sums = parse_summaries(p30.get("summaries", []))
        samples = p30["samples"]
        cap = sums[0]["cap"] if sums else 7
        add(sums and all(x["loaded"] <= cap for x in sums),
            f"pinea30 loaded <= cap({cap}) at every phase: {[x['loaded'] for x in sums]}")
        phases = ["baseline", "opened30", "idle150", "after-restore"]
        for phase, summ in zip(phases, sums):
            fp = samples[phase]["uss_mb"]
            dev = abs(summ["total_mb"] - fp) / fp if fp else 1
            add(dev <= 0.10,
                f"pinea30 {phase} panel {summ['total_mb']}MB vs USS {fp}MB dev {dev:.1%} <= 10%")
        idle_uss = samples["idle150"]["uss_mb"]
        opened_uss = samples["opened30"]["uss_mb"]
        # Windows 温存冻结（TrySuspendAsync）会把闲置期的 5 个温存标签压到
        # 很低（idle150 常见只有 opened30 的一半），恢复峰值相对 idle150 会
        # 超过 1.3x 但相对 opened30 正常；基准取两者较大值。
        peak_base = max(idle_uss, opened_uss)
        peak = max([t["uss_mb"] for t in samples.get("ticks", [])] + [idle_uss])
        add(peak <= peak_base * 1.30,
            f"pinea30 restore peak {peak}MB <= max(idle150 {idle_uss}, opened30 {opened_uss})MB * 1.30")
        p50 = p30.get("restore_p50_s")
        add(p50 is not None and p50 < 2.5,
            f"pinea30 cold restore p50 {p50}s < 2.5s (n={len(p30.get('restore_latency_s', []))})")

    rw = results.get("pinea-runaway")
    if rw:
        samples = rw["samples"]
        fg, hidden = samples["fg70"]["uss_mb"], samples["hidden200"]["uss_mb"]
        add(hidden <= fg * 0.45,
            f"pinea-runaway hidden200 {hidden}MB <= fg70 {fg}MB * 0.45 (reclaim >= 55%)")
        sums = parse_summaries(rw.get("summaries", []))
        if sums:
            add(sums[-1]["loaded"] <= 2,
                f"pinea-runaway loaded after hide = {sums[-1]['loaded']} <= 2")

    cmax = results.get("chrome30-max")
    if cmax and p30:
        pref = cmax.get("pref_performance_tuning", {})
        add(pref.get("high_efficiency_mode", {}).get("state") == 2,
            f"chrome30-max Memory Saver pref retained: {pref}")
        p_idle = p30["samples"]["idle150"]["uss_mb"]
        c_idle = cmax["samples"]["idle150"]["uss_mb"]
        add(p_idle < c_idle,
            f"pinea30 idle150 {p_idle}MB < chrome30-max idle150 {c_idle}MB")

    crun = results.get("chrome-runaway")
    if crun and rw:
        ps, cs = rw["samples"], crun["samples"]
        p_fg, p_hid = ps["fg70"]["uss_mb"], ps["hidden200"]["uss_mb"]
        c_fg, c_hid = cs["fg70"]["uss_mb"], cs["hidden200"]["uss_mb"]
        p_re, c_re = 1 - p_hid / p_fg, 1 - c_hid / c_fg
        add(p_re > c_re,
            f"pinea-runaway reclaim {p_re:.1%} > chrome-runaway "
            f"{c_re:.1%} (pinea {p_fg}->{p_hid}MB, chrome {c_fg}->{c_hid}MB)")
    return checks


# ---------- metadata / baseline ----------
def _win_version():
    try:
        return sys.getwindowsversion()
    except Exception:
        return None


def _chrome_version():
    try:
        appdir = os.path.dirname(CHROME_BIN)
        vers = [d for d in os.listdir(appdir)
                if os.path.isdir(os.path.join(appdir, d)) and d[:1].isdigit()]
        return sorted(vers, key=lambda s: [int(x) for x in s.split(".") if x.isdigit()])[-1] if vers else "?"
    except Exception:
        return "?"


def _webview2_version():
    try:
        import winreg
        key = r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
        for hive, flag in ((winreg.HKEY_LOCAL_MACHINE, winreg.KEY_WOW64_32KEY),
                           (winreg.HKEY_LOCAL_MACHINE, winreg.KEY_WOW64_64KEY),
                           (winreg.HKEY_CURRENT_USER, 0)):
            try:
                with winreg.OpenKey(hive, key, 0, winreg.KEY_READ | flag) as k:
                    val, _ = winreg.QueryValueEx(k, "pv")
                    if val:
                        return str(val)
            except OSError:
                continue
    except Exception:
        pass
    return "?"


def env_meta():
    try:
        wv = _win_version()
        win_ver = f"Windows {wv.major}.{wv.minor} build {wv.build}"
    except Exception:
        win_ver = "Windows ?"
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as k:
            cpu = winreg.QueryValueEx(k, "ProcessorNameString")[0].strip()
    except Exception:
        cpu = os.environ.get("PROCESSOR_IDENTIFIER", "?")
    mem_gb = round(psutil.virtual_memory().total / 1024 ** 3)
    ncpu = os.cpu_count()
    power_state, power_line = "AC Power", "no battery (desktop)"
    try:
        batt = psutil.sensors_battery()
        if batt is not None:
            if batt.power_plugged:
                power_state = "AC Power"
                power_line = f"AC Power ({batt.percent:.0f}%)"
            else:
                power_state = "Battery Power"
                power_line = f"Battery Power ({batt.percent:.0f}%)"
    except Exception:
        pass
    return {
        "date": time.strftime("%Y-%m-%d"),
        "time": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "machine": f"{cpu}, {ncpu} logical cores / {mem_gb}GB, {win_ver}",
        "engines": f"WebView2 runtime {_webview2_version()}, Chrome {_chrome_version()}",
        "metric": "USS MB (psutil memory_full_info().uss, private working set equivalent) "
                  "for process tree; WebView2 children by main-process tree + cmdline data-dir marker; "
                  "CPU% = user+system seconds delta (100% = 1 core)",
        "power_state": power_state,
        "power_line": power_line,
        "pinea_bin": PINEA_BIN,
        "chrome_bin": CHROME_BIN,
    }


def numeric_phases(sc, phases):
    sums = parse_summaries(sc.get("summaries", []))
    out = {}
    for label, s in zip(phases, sums):
        smp = sc["samples"].get(label, {})
        out[label] = {
            "loaded": s.get("loaded"), "live": s.get("live"),
            "warm": s.get("warm"), "cold": s.get("cold"),
            "archived": s.get("archived"),
            "panel_mb": s.get("total_mb"),
            "uss_mb": smp.get("uss_mb"),
            "procs": smp.get("procs"),
        }
    return out


def build_baseline_windows(results, meta):
    win = {
        "date": meta["date"],
        "machine": meta["machine"],
        "engines": meta["engines"],
        "metric": meta["metric"],
        "power_state": meta["power_state"],
        "note": "Single run per scenario. Windows real-machine scope; USS = psutil memory_full_info().uss "
                "(unique set size, private-working-set equivalent), RSS and commit also recorded in results.json; "
                "WebView2 children attributed by main-process tree plus msedgewebview2.exe cmdline data-dir marker; "
                "Chrome attributed by descendants of the launched browser process; both WebView2 and Chrome launched "
                "with --no-sandbox (same as Linux/macOS bench, required under nested sandbox); 30 origins use 127.0.0.1..127.0.0.30 (Windows routes 127.0.0.0/8); "
                "Pinea data isolated via APPDATA/LOCALAPPDATA overrides. See bench/README.md.",
    }
    idle = results.get("idle")
    if idle:
        ic = idle.get("idle_cpu", {})
        win["idle"] = {
            "baseline_uss_mb": idle.get("baseline_uss_mb"),
            "idle60_uss_mb": idle.get("idle60_uss_mb"),
            "idle_cpu_pct": ic.get("total_pct"),
            "main_cpu_pct": ic.get("main_pct"),
            "shell_ui_cpu_pct": ic.get("shell_ui_pct"),
            "webview_browser_cpu_pct": ic.get("webview_browser_pct"),
            "other_renderers_cpu_pct": ic.get("other_renderers_pct"),
            "gpu_utility_cpu_pct": ic.get("gpu_utility_pct"),
            "window_s": ic.get("window_s"),
        }
    p30 = results.get("pinea30")
    if p30:
        phases = numeric_phases(p30, ["baseline", "opened30", "idle150", "after-restore"])
        idle_uss = phases.get("idle150", {}).get("uss_mb", 0) or 0
        peak = max([t["uss_mb"] for t in p30["samples"].get("ticks", [])] + [idle_uss])
        phases["restore_peak_uss_mb"] = peak
        phases["restore_p50_s"] = p30.get("restore_p50_s")
        phases["restore_latency_s"] = p30.get("restore_latency_s")
        win["pinea30"] = phases
    rw = results.get("pinea-runaway")
    if rw:
        s = rw["samples"]
        fg = s["fg70"]["uss_mb"]
        hid = s["hidden200"]["uss_mb"]
        sums = parse_summaries(rw.get("summaries", []))
        win["pinea_runaway"] = {
            "baseline_uss_mb": s["baseline"]["uss_mb"],
            "fg70_uss_mb": fg,
            "hidden200_uss_mb": hid,
            "reclaim_ratio": round(1 - hid / fg, 3) if fg else None,
            "loaded_hidden": sums[-1]["loaded"] if sums else None,
        }
    cmax = results.get("chrome30-max")
    if cmax:
        m = {}
        for label in ["baseline", "opened30", "idle30", "idle60", "idle90", "idle120",
                      "idle150", "after-restore"]:
            if label in cmax["samples"]:
                m[label] = {"uss_mb": cmax["samples"][label]["uss_mb"],
                            "procs": cmax["samples"][label]["procs"]}
        win["chrome30-max"] = {
            "samples_uss_mb": m,
            "tabs_after_idle": cmax.get("tabs_after_idle"),
            "restore_p50_s": cmax.get("restore_p50_s"),
            "pref_performance_tuning": cmax.get("pref_performance_tuning"),
        }
    cdef = results.get("chrome30-default")
    if cdef:
        m = {label: {"uss_mb": cdef["samples"][label]["uss_mb"]}
             for label in ["baseline", "opened30", "idle150", "after-restore"]
             if label in cdef["samples"]}
        win["chrome30-default"] = {"samples_uss_mb": m,
                                   "tabs_after_idle": cdef.get("tabs_after_idle")}
    crun = results.get("chrome-runaway")
    if crun:
        s = crun["samples"]
        fg = s["fg70"]["uss_mb"]
        hid = s["hidden200"]["uss_mb"]
        win["chrome_runaway_memory_saver_max"] = {
            "baseline_uss_mb": s["baseline"]["uss_mb"],
            "fg70_uss_mb": fg,
            "hidden200_uss_mb": hid,
            "reclaim_ratio": round(1 - hid / fg, 3) if fg else None,
            "tabs_after_hide": crun.get("tabs"),
        }
    return win


def write_baseline(results, meta):
    try:
        base = json.load(open(BASELINE))
    except Exception:
        base = {}
    base["windows"] = build_baseline_windows(results, meta)
    json.dump(base, open(BASELINE, "w"), indent=1, ensure_ascii=False)
    print("== baseline.json windows section updated ==", flush=True)


def main():
    args = sys.argv[1:]
    write_base = "--write-baseline" in args
    phases = [a for a in args if not a.startswith("--")] or [
        "idle", "pinea30", "pinea-runaway", "chrome30-max"]
    meta = env_meta()
    print(f"Pinea Windows bench | {meta['machine']} | {meta['engines']}", flush=True)
    print(f"power: {meta['power_line']}", flush=True)
    if meta["power_state"] != "AC Power":
        print("WARN: 当前未接电源（Battery Power），Windows 可能降频/降功耗，"
              "正式数字请接电后复跑；本次结果会在 baseline 的 power_state 注明", flush=True)
    print(f"pinea={PINEA_BIN}\nchrome={CHROME_BIN}\nout={ROOT}", flush=True)
    ran_bench = any(ph != "idle-attach" for ph in phases)
    if ran_bench:
        start_server()
    for ph in phases:
        print(f"===== phase {ph} {time.strftime('%H:%M:%S')} =====", flush=True)
        if ph == "idle":
            scenario_idle()
        elif ph == "idle-attach":
            scenario_idle_attach()
        elif ph == "pinea30":
            scenario_pinea30()
        elif ph == "pinea-runaway":
            scenario_pinea_runaway()
        elif ph == "chrome30-max":
            scenario_chrome30("chrome30-max", {"performance_tuning": {
                "high_efficiency_mode": {"state": 2, "aggressiveness": 2,
                                         "time_before_discard_in_minutes": 2}}})
        elif ph == "chrome30-default":
            scenario_chrome30("chrome30-default", {})
        elif ph == "chrome-runaway":
            scenario_chrome_runaway()
        else:
            print("unknown phase", ph, flush=True)
    print("ALL DONE", flush=True)
    results = json.load(open(RESULTS)) if os.path.exists(RESULTS) else {}
    meta["finished_at"] = time.strftime("%Y-%m-%dT%H:%M:%S%z")
    json.dump(meta, open(os.path.join(ROOT, "meta.json"), "w"), indent=1, ensure_ascii=False)
    checks = check_results(results) if ran_bench else []
    failed = 0
    for ok, msg in checks:
        print(f"  [{'PASS' if ok else 'FAIL'}] {msg}", flush=True)
        failed += 0 if ok else 1
    if checks:
        print(f"CHECKS: {len(checks) - failed}/{len(checks)} passed", flush=True)
    if write_base and ran_bench:
        write_baseline(results, meta)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
