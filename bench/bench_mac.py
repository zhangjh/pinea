#!/usr/bin/env python3
"""松针 Pinea macOS 真机资源基准 / Pinea real-machine benchmark (macOS).

对照 Linux 机制基准 bench.py，在真实 macOS（WKWebView + Chrome）上量四项：
  python3 bench/bench_mac.py idle pinea30 pinea-runaway chrome30-max
可选参数：--write-baseline（结束后把结果并入 bench/baseline.json 的 macos 段）。
默认无参数时跑全部四项；场景顺序即参数顺序。结果写 BENCH_OUT（默认
bench/out-mac/）下 results.json / samples.csv / beacons.log / 各场景日志。

口径：
- 内存 = 进程 phys_footprint（proc_pid_rusage RUSAGE_INFO_V4），活动监视器
  「内存」同口径，单位 MB；同时附带 rss 求和仅作参考。
- CPU = user_time + system_time 差分（100% = 1 核）。
- Pinea 的 WKWebView XPC 子进程挂在 launchd 下（ppid=1），不能靠进程树；
  与 src/rust/gc.rs 的 capture_baseline 同口径：启动前记录系统里已有的
  com.apple.WebKit.* 进程集合，启动后新增的归属 Pinea，加上主进程及其子孙。
- Chrome 按可执行路径位于同一 .app 包内归属（跑前要求没有其他 Chrome 实例）。
- Pinea 数据目录用 HOME 指向 bench/out-mac/data-<name>/home 隔离
  （macOS 上 app_data_dir() 读 HOME），WebKit 站点存储仍走系统默认路径。
- 30 个标签用 h1.localhost … h30.localhost 区分 site/origin（macOS 默认不
  路由 127.0.0.0/8，只有 127.0.0.1；*.localhost 由系统解析到回环）；冷恢复
  计时由外壳 JS 通过 update_settings 把激活时间戳写进 SQLite（WKWebView 会
  拦截 pinea:// 页面到 http://127.0.0.1 的 fetch），页面加载仍以 /beacon 为准。
口径与阈值见 bench/README.md。
"""
import csv, ctypes, json, os, plistlib, shutil, signal, socket, sqlite3
import statistics, subprocess, sys, threading, time, urllib.parse, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BENCH_DIR = os.path.dirname(os.path.abspath(__file__))
ROOT = os.environ.get("BENCH_OUT", os.path.join(BENCH_DIR, "out-mac"))
os.makedirs(ROOT, exist_ok=True)
PORT = int(os.environ.get("BENCH_PORT", "8931"))
RESULTS = os.path.join(ROOT, "results.json")
BASELINE = os.path.join(BENCH_DIR, "baseline.json")


def _default_pinea_bin():
    for cand in (os.path.join(BENCH_DIR, "..", "src", "target", "release", "pinea"),
                 os.path.join(BENCH_DIR, "..", "target", "release", "pinea")):
        if os.path.exists(cand):
            return os.path.normpath(cand)
    return os.path.join(BENCH_DIR, "..", "src", "target", "release", "pinea")


PINEA_BIN = os.environ.get("PINEA_BIN", _default_pinea_bin())
CHROME_BIN = os.environ.get(
    "CHROME_BIN", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
CHROME_PREFIX = CHROME_BIN.split(".app/", 1)[0] + ".app/" if ".app/" in CHROME_BIN else CHROME_BIN
beacons = []  # (t, path, query dict)
beacon_lock = threading.Lock()
_proc_lock = threading.Lock()
CDP_PORT = None
CAFFEINATE = None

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


class _V6Server(ThreadingHTTPServer):
    address_family = socket.AF_INET6

    def server_bind(self):
        self.socket.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
        super().server_bind()


def start_server():
    srv = ThreadingHTTPServer(("0.0.0.0", PORT), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    try:
        # *.localhost may resolve to ::1 first; serve both families.
        srv6 = _V6Server(("::", PORT), H)
        threading.Thread(target=srv6.serve_forever, daemon=True).start()
    except Exception as e:
        print(f"WARN: IPv6 loopback listener unavailable: {e}", flush=True)
    return srv


# ---------- macOS process accounting (libproc) ----------
_libproc = ctypes.CDLL("/usr/lib/libproc.dylib")


class _RusageV4(ctypes.Structure):
    # sys/resource.h rusage_info_v4：uuid[16] 后 35 个 u64。
    _fields_ = [
        ("uuid", ctypes.c_uint8 * 16),
        ("user_time", ctypes.c_uint64),
        ("system_time", ctypes.c_uint64),
        ("pkg_idle_wkups", ctypes.c_uint64),
        ("interrupt_wkups", ctypes.c_uint64),
        ("pageins", ctypes.c_uint64),
        ("wired_size", ctypes.c_uint64),
        ("resident_size", ctypes.c_uint64),
        ("phys_footprint", ctypes.c_uint64),
        ("proc_start_abstime", ctypes.c_uint64),
        ("proc_exit_abstime", ctypes.c_uint64),
        ("rest", ctypes.c_uint64 * 25),
    ]


_libproc.proc_listallpids.argtypes = [ctypes.c_void_p, ctypes.c_int]
_libproc.proc_listallpids.restype = ctypes.c_int
_libproc.proc_pidpath.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
_libproc.proc_pidpath.restype = ctypes.c_int
_libproc.proc_pidinfo.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_uint64,
                                 ctypes.c_void_p, ctypes.c_int]
_libproc.proc_pidinfo.restype = ctypes.c_int
_libproc.proc_pid_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
_libproc.proc_pid_rusage.restype = ctypes.c_int


def list_processes():
    """All processes with ppid / exec path / phys_footprint / cpu time."""
    need = _libproc.proc_listallpids(None, 0)
    if need <= 0:
        return []
    buf = (ctypes.c_int * (need + 128))()
    n = _libproc.proc_listallpids(buf, ctypes.sizeof(buf))
    out = []
    for i in range(n):
        pid = int(buf[i])
        if pid <= 0:
            continue
        pbuf = ctypes.create_string_buffer(4096)
        if _libproc.proc_pidpath(pid, pbuf, 4096) <= 0:
            continue
        path = pbuf.value.decode("utf-8", "replace")
        bbuf = ctypes.create_string_buffer(256)
        if _libproc.proc_pidinfo(pid, 3, 0, bbuf, 256) < 20:  # PROC_PIDTBSDINFO
            continue
        ppid = int.from_bytes(bbuf.raw[16:20], "little")
        ru = _RusageV4()
        if _libproc.proc_pid_rusage(pid, 4, ctypes.byref(ru)) != 0:
            continue  # other users' processes / exited
        out.append({
            "pid": pid, "ppid": ppid, "path": path,
            "start": int(ru.proc_start_abstime),
            "phys": int(ru.phys_footprint),
            "resident": int(ru.resident_size),
            "cpu_ns": int(ru.user_time) + int(ru.system_time),
        })
    return out


def is_webkit_helper(path):
    return "/com.apple.WebKit." in path


def webkit_baseline():
    return {(p["pid"], p["start"]) for p in list_processes() if is_webkit_helper(p["path"])}


def pinea_paths():
    real = os.path.realpath(PINEA_BIN)
    return (real, "/Pinea.app/")


def matching_procs(pred):
    return [p for p in list_processes() if pred(p)]


def wait_no_procs(pred, timeout=10):
    t0 = time.time()
    while time.time() - t0 < timeout:
        if not matching_procs(pred):
            return True
        time.sleep(0.5)
    return not matching_procs(pred)


def sample(label, kind, baseline=None, main_pid=None, log=True):
    """Sample footprint/CPU for Pinea (kind='pinea') or Chrome (kind='chrome')."""
    with _proc_lock:
        procs = list_processes()
        by_pid = {p["pid"]: p for p in procs}
        picked = set()
        if kind == "pinea":
            if main_pid in by_pid:
                frontier = [main_pid]
                while frontier:
                    pid = frontier.pop()
                    if pid in picked:
                        continue
                    picked.add(pid)
                    frontier += [p["pid"] for p in procs if p["ppid"] == pid]
            base = baseline or set()
            for p in procs:
                if is_webkit_helper(p["path"]) and (p["pid"], p["start"]) not in base:
                    picked.add(p["pid"])
        else:  # chrome
            for p in procs:
                if p["path"].startswith(CHROME_PREFIX):
                    picked.add(p["pid"])
            if main_pid in by_pid:
                picked.add(main_pid)
    total_fp = total_rss = total_cpu = 0
    detail = []
    for pid in sorted(picked):
        p = by_pid.get(pid)
        if not p:
            continue
        total_fp += p["phys"]
        total_rss += p["resident"]
        total_cpu += p["cpu_ns"]
        detail.append({
            "pid": pid, "name": os.path.basename(p["path"])[:48],
            "fp_mb": round(p["phys"] / 1048576, 2),
            "cpu_ms": round(p["cpu_ns"] / 1e6, 1),
            "start": p["start"],
        })
    detail.sort(key=lambda d: -d["fp_mb"])
    s = {
        "t": round(time.time(), 3), "label": label,
        "footprint_mb": round(total_fp / 1048576, 1),
        "rss_mb": round(total_rss / 1048576, 1),
        "procs": len(detail), "cpu_ns": total_cpu, "detail": detail,
    }
    with open(os.path.join(ROOT, "samples.csv"), "a", newline="") as f:
        csv.writer(f).writerow([s["t"], label, s["footprint_mb"], s["rss_mb"],
                                s["procs"], total_cpu])
    if log:
        top = [(d["fp_mb"], d["pid"], d["name"]) for d in detail[:3]]
        print(f"[{label}] footprint={s['footprint_mb']}MB rss={s['rss_mb']}MB "
              f"procs={len(detail)} top={top}", flush=True)
    return s


def cpu_pct(a, b):
    dt = b["t"] - a["t"]
    if dt <= 0:
        return None
    return round((b["cpu_ns"] - a["cpu_ns"]) / 1e9 / dt * 100, 2)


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
def prepare_pinea_home(name, settings):
    base = os.path.join(ROOT, f"data-{name}")
    shutil.rmtree(base, ignore_errors=True)
    home = os.path.join(base, "home")
    d = os.path.join(home, "Library", "Application Support", "cn.zhangjh.pinea")
    os.makedirs(d, exist_ok=True)
    conn = sqlite3.connect(os.path.join(d, "pinea.db"))
    conn.execute("CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    for k, v in settings.items():
        conn.execute("INSERT OR REPLACE INTO settings VALUES (?,?)", (k, str(v)))
    conn.commit()
    conn.close()
    return home


def check_pinea_clean():
    pred = lambda p: p["path"].startswith(pinea_paths()) or "/target/release/pinea" in p["path"]
    left = matching_procs(pred)
    if left:
        raise RuntimeError(
            "检测到已在运行的松针进程，请先完全退出松针再跑基准: "
            + ", ".join(f"{p['pid']}:{p['path']}" for p in left[:3]))


def run_pinea(name, script_lines, settings, phases):
    """Run one Pinea E2E scenario; phases = labels for successive E2E_SUMMARY."""
    check_pinea_clean()
    home = prepare_pinea_home(name, settings)
    script = os.path.join(ROOT, f"e2e-{name}.txt")
    open(script, "w").write("\n".join(script_lines) + "\n")
    log = open(os.path.join(ROOT, f"pinea-{name}.log"), "w")
    base = webkit_baseline()
    env = dict(os.environ)
    env["HOME"] = home
    env["PINEA_E2E"] = script
    t_launch = time.time()
    proc = subprocess.Popen([PINEA_BIN], env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                            text=True)
    main_pid = proc.pid
    stop_tick = threading.Event()
    ticks = []

    def ticker():
        while not stop_tick.wait(10):
            if proc.poll() is None:
                try:
                    ticks.append(sample(f"{name}:tick", "pinea", base, main_pid, log=False))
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
            samples[label] = sample(f"{name}:{label}", "pinea", base, main_pid)
        if "E2E_DONE" in line:
            break
        if time.time() > deadline:
            print("  deadline hit", flush=True)
            break
    stop_tick.set()
    time.sleep(1.5)
    if proc.poll() is None:
        samples["final"] = sample(f"{name}:final", "pinea", base, main_pid)
    proc.terminate()
    try:
        proc.wait(timeout=8)
    except Exception:
        proc.kill()
        proc.wait(timeout=5)
    log.close()
    # Wait for WebKit XPC helpers to exit so the next scenario's baseline is clean.
    t0 = time.time()
    while time.time() - t0 < 15:
        helpers = [p for p in list_processes()
                   if is_webkit_helper(p["path"]) and (p["pid"], p["start"]) not in base]
        if not helpers:
            break
        time.sleep(0.5)
    samples["ticks"] = [{"t": t["t"], "footprint_mb": t["footprint_mb"],
                         "procs": t["procs"]} for t in ticks]
    return {"samples": samples, "lines": lines, "main_pid": main_pid,
            "t_launch": round(t_launch, 3), "home": home}


def summaries_of(lines):
    return [l for _, l in lines if "E2E_SUMMARY" in l]


def parse_summaries(lines):
    out = []
    for line in lines:
        m = dict(re.findall(r"(loaded|live|warm|cold|archived|total_mb|cap)=(\d+)", line))
        if m:
            out.append({k: int(v) for k, v in m.items()})
    return out


def restore_latencies(home, since):
    """Read the restore log the shell JS writes into settings.search_engine.

    WKWebView blocks fetch from the pinea:// shell page to http://127.0.0.1,
    so on macOS the restore loop persists its timestamps via update_settings
    (SQLite) instead of /log beacons; page loads still report heavy-loaded.
    """
    db = os.path.join(home, "Library", "Application Support",
                      "cn.zhangjh.pinea", "pinea.db")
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


def scenario_idle():
    lines = ["wait 6000", "summary", "wait 30000", "summary", "wait 30000", "summary"]
    r = run_pinea("idle", lines, {}, ["baseline", "idle30", "idle60"])
    samples = r["samples"]
    main_pid = r["main_pid"]
    a, m, b = samples["baseline"], samples["idle30"], samples["idle60"]
    dt = b["t"] - a["t"]
    # 外壳 UI 渲染进程 = 启动最早的 WebContent（与 gc.rs 的 ui_renderer 判定一致）。
    wcs = [d for d in b["detail"] if "WebContent" in d["name"]]
    shell_pid = min(wcs, key=lambda d: (d["start"], d["pid"]))["pid"] if wcs else None
    amap = {d["pid"]: d for d in a["detail"]}
    bmap = {d["pid"]: d for d in b["detail"]}
    groups = {"main": 0.0, "shell_ui": 0.0, "other_helpers": 0.0}
    per = []
    for pid, d in bmap.items():
        prev = amap.get(pid, {}).get("cpu_ms", 0.0)
        dms = d["cpu_ms"] - prev
        pct = round(dms / 1000 / dt * 100, 2) if dt > 0 else 0.0
        g = "main" if pid == main_pid else ("shell_ui" if pid == shell_pid else "other_helpers")
        groups[g] += pct
        per.append({"pid": pid, "name": d["name"], "role": g,
                    "cpu_ms_delta": round(dms, 1), "cpu_pct": pct})
    per.sort(key=lambda d: -d["cpu_pct"])
    idle_cpu = {
        "window_s": round(dt, 1),
        "total_pct": cpu_pct(a, b),
        "total_pct_30s": cpu_pct(a, m),
        "main_pct": round(groups["main"], 2),
        "shell_ui_pct": round(groups["shell_ui"], 2),
        "other_helpers_pct": round(groups["other_helpers"], 2),
        "per_proc": per,
    }
    print(f"  idle CPU: total={idle_cpu['total_pct']}% main={idle_cpu['main_pct']}% "
          f"shell_ui={idle_cpu['shell_ui_pct']}% other={idle_cpu['other_helpers_pct']}% "
          f"over {idle_cpu['window_s']}s", flush=True)
    save_result("idle", {
        "samples": samples, "summaries": summaries_of(r["lines"]),
        "main_pid": main_pid, "idle_cpu": idle_cpu,
        "baseline_footprint_mb": a["footprint_mb"], "idle60_footprint_mb": b["footprint_mb"],
        "launch_wall_ts": r["t_launch"],
    })


def scenario_pinea30():
    # macOS 默认不路由 127.0.0.0/8（只有 127.0.0.1），用 *.localhost 子域在
    # 127.0.0.1 上得到 30 个不同 site/origin；也保证 Chrome 侧同口径。
    # 12s（跨过 4s 周期 tick 的 8s 采样点）再取 baseline：v1.2.0 启动初始化
    # 比首轮 tick 慢，6s 时面板仍是 4s tick 的读数（主进程尚未涨到稳态），
    # 与同刻外部 footprint 的偏差是采样时序而非记账口径问题（2026-12-31 实测）。
    lines = ["wait 12000", "summary"]
    for i in range(1, 31):
        lines.append(f"open http://h{i}.localhost:{PORT}/heavy?i={i}&mb=32&dom=3000")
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
    lats, detail = restore_latencies(r["home"], since)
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
             f"open http://runaway.localhost:{PORT}/runaway?cap=900&rate=25"]
    for i in range(1, 11):
        lines.append(f"open http://light{i}.localhost:{PORT}/light?i={i}")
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
    left = matching_procs(lambda p: p["path"].startswith(CHROME_PREFIX))
    if left:
        raise RuntimeError("检测到已在运行的 Google Chrome，请先完全退出 Chrome 再跑 chrome 场景: "
                           f"{len(left)} 个进程（主进程 {left[0]['pid']}）")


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
        # performance_tuning.* 在 Chrome 里属于 Local State（不是 profile Preferences）。
        json.dump({"performance_tuning": prefs_extra["performance_tuning"]},
                  open(os.path.join(datadir, "Local State"), "w"))
    CDP_PORT = free_port()
    env = dict(os.environ)
    env.pop("PINEA_E2E", None)
    logpath = os.path.join(ROOT, f"chrome-{name}.log")
    log = open(logpath, "w")
    proc = subprocess.Popen(
        # --no-sandbox 与 Linux bench.py 保持同口径（bench 环境/嵌套沙盒下
        # Chrome 自带沙盒无法初始化会崩溃循环）；渲染、进程模型不变。
        [CHROME_BIN, "--no-sandbox", "--no-first-run", "--no-default-browser-check",
         "--disable-extensions", "--use-mock-keychain",
         f"--user-data-dir={datadir}", f"--remote-debugging-port={CDP_PORT}",
         "--window-size=1440,900", "--window-position=40,40", "about:blank"],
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


def chrome_kill(proc):
    ours = [p["pid"] for p in matching_procs(lambda p: p["path"].startswith(CHROME_PREFIX))]
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except Exception:
            proc.kill()
    t0 = time.time()
    while time.time() - t0 < 12:
        left = [p["pid"] for p in matching_procs(
            lambda p: p["path"].startswith(CHROME_PREFIX))]
        if not left:
            return
        time.sleep(0.5)
    for pid in ours:
        try:
            os.kill(pid, signal.SIGKILL)
        except Exception:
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
            t = cdp_new(f"http://h{i}.localhost:{PORT}/heavy?i={i}&mb=32&dom=3000")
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
        # Cold restore timing: activate each tab and wait for its heavy-loaded beacon.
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
            "launch_wall_ts": round(t0, 3),
        }
    finally:
        chrome_kill(proc)
    save_result(name, result)


def scenario_chrome_runaway():
    prefs = {"performance_tuning": {"high_efficiency_mode":
             {"state": 2, "aggressiveness": 2, "time_before_discard_in_minutes": 2}}}
    proc, _ = chrome_launch("chrome-runaway", prefs)
    try:
        samples = {}
        time.sleep(6)
        samples["baseline"] = sample("chrome-runaway:baseline", "chrome", main_pid=proc.pid)
        rw = cdp_new(f"http://runaway.localhost:{PORT}/runaway?cap=900&rate=25")
        light_ids = []
        for i in range(1, 11):
            t = cdp_new(f"http://light{i}.localhost:{PORT}/light?i={i}")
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
        chrome_kill(proc)


# ---------- thresholds ----------
import re


def percentile(xs, p):
    xs = sorted(xs)
    if not xs:
        return None
    k = max(0, min(len(xs) - 1, int(round((len(xs) - 1) * p))))
    return xs[k]


def check_results(results):
    """macOS thresholds mirror bench/README.md; returns [(ok, message)]."""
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
            fp = samples[phase]["footprint_mb"]
            dev = abs(summ["total_mb"] - fp) / fp if fp else 1
            add(dev <= 0.10,
                f"pinea30 {phase} panel {summ['total_mb']}MB vs footprint {fp}MB dev {dev:.1%} <= 10%")
        idle = samples["idle150"]["footprint_mb"]
        peak = max([t["footprint_mb"] for t in samples.get("ticks", [])] + [idle])
        add(peak <= idle * 1.30,
            f"pinea30 restore peak {peak}MB <= idle150 {idle}MB * 1.30")
        p50 = p30.get("restore_p50_s")
        add(p50 is not None and p50 < 2.5,
            f"pinea30 cold restore p50 {p50}s < 2.5s (n={len(p30.get('restore_latency_s', []))})")

    rw = results.get("pinea-runaway")
    if rw:
        samples = rw["samples"]
        fg, hidden = samples["fg70"]["footprint_mb"], samples["hidden200"]["footprint_mb"]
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
        p_idle = p30["samples"]["idle150"]["footprint_mb"]
        c_idle = cmax["samples"]["idle150"]["footprint_mb"]
        add(p_idle < c_idle,
            f"pinea30 idle150 {p_idle}MB < chrome30-max idle150 {c_idle}MB")

    crun = results.get("chrome-runaway")
    if crun and rw:
        ps, cs = rw["samples"], crun["samples"]
        p_fg, p_hid = ps["fg70"]["footprint_mb"], ps["hidden200"]["footprint_mb"]
        c_fg, c_hid = cs["fg70"]["footprint_mb"], cs["hidden200"]["footprint_mb"]
        p_re, c_re = 1 - p_hid / p_fg, 1 - c_hid / c_fg
        add(p_re > c_re,
            f"pinea-runaway reclaim {p_re:.1%} > chrome-runaway "
            f"{c_re:.1%} (pinea {p_fg}->{p_hid}MB, chrome {c_fg}->{c_hid}MB)")
    return checks


# ---------- metadata / baseline ----------
def env_meta():
    def run(*cmd):
        try:
            return subprocess.run(cmd, capture_output=True, text=True, timeout=15).stdout.strip()
        except Exception:
            return ""
    mac = subprocess.run(["sw_vers"], capture_output=True, text=True).stdout.splitlines()
    def _field(lines, key):
        for l in lines:
            if l.startswith(key + ":"):
                return l.split(":", 1)[1].strip()
        return "?"
    product = _field(mac, "ProductVersion")
    build = _field(mac, "BuildVersion")
    model = run("sysctl", "-n", "hw.model")
    chip = run("sysctl", "-n", "machdep.cpu.brand_string")
    mem_gb = round(int(run("sysctl", "-n", "hw.memsize") or 0) / 1024 ** 3)
    ncpu = run("sysctl", "-n", "hw.ncpu")
    batt = run("pmset", "-g", "batt")
    power_line = batt.splitlines()[0] if batt else "unknown"
    power_state = "AC Power" if "AC Power" in batt else ("Battery Power" if "Battery" in batt else "unknown")
    chrome_ver = "?"
    try:
        with open("/Applications/Google Chrome.app/Contents/Info.plist", "rb") as f:
            chrome_ver = plistlib.load(f).get("CFBundleShortVersionString", "?")
    except Exception:
        pass
    return {
        "date": time.strftime("%Y-%m-%d"),
        "time": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "machine": f"{model}, {chip} {ncpu} cores / {mem_gb}GB, macOS {product} ({build})",
        "engines": f"WKWebView (macOS {product} Safari engine), Chrome {chrome_ver}",
        "metric": "phys_footprint MB (proc_pid_rusage RUSAGE_INFO_V4) incl. WebKit XPC helpers via pre-launch baseline diff; CPU% = user+system ns delta (100% = 1 core)",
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
            "footprint_mb": smp.get("footprint_mb"),
            "procs": smp.get("procs"),
        }
    return out


def build_baseline_macos(results, meta):
    mac = {
        "date": meta["date"],
        "machine": meta["machine"],
        "engines": meta["engines"],
        "metric": meta["metric"],
        "power_state": meta["power_state"],
        "note": "Single run per scenario. macOS real-machine scope; phys_footprint = proc_pid_rusage (Activity Monitor Memory), includes WKWebView XPC helpers attributed by pre-launch baseline diff; Chrome helpers attributed by app bundle path and launched with --no-sandbox (same flag as Linux bench); 30 origins use h1..h30.localhost since macOS does not route 127.0.0.0/8. See bench/README.md.",
    }
    idle = results.get("idle")
    if idle:
        ic = idle.get("idle_cpu", {})
        mac["idle"] = {
            "baseline_footprint_mb": idle.get("baseline_footprint_mb"),
            "idle60_footprint_mb": idle.get("idle60_footprint_mb"),
            "idle_cpu_pct": ic.get("total_pct"),
            "main_cpu_pct": ic.get("main_pct"),
            "shell_ui_cpu_pct": ic.get("shell_ui_pct"),
            "other_helpers_cpu_pct": ic.get("other_helpers_pct"),
            "window_s": ic.get("window_s"),
        }
    p30 = results.get("pinea30")
    if p30:
        phases = numeric_phases(p30, ["baseline", "opened30", "idle150", "after-restore"])
        idle = phases.get("idle150", {}).get("footprint_mb", 0) or 0
        peak = max([t["footprint_mb"] for t in p30["samples"].get("ticks", [])] + [idle])
        phases["restore_peak_footprint_mb"] = peak
        phases["restore_p50_s"] = p30.get("restore_p50_s")
        phases["restore_latency_s"] = p30.get("restore_latency_s")
        mac["pinea30"] = phases
    rw = results.get("pinea-runaway")
    if rw:
        s = rw["samples"]
        fg = s["fg70"]["footprint_mb"]
        hid = s["hidden200"]["footprint_mb"]
        sums = parse_summaries(rw.get("summaries", []))
        mac["pinea_runaway"] = {
            "baseline_footprint_mb": s["baseline"]["footprint_mb"],
            "fg70_footprint_mb": fg,
            "hidden200_footprint_mb": hid,
            "reclaim_ratio": round(1 - hid / fg, 3) if fg else None,
            "loaded_hidden": sums[-1]["loaded"] if sums else None,
        }
    cmax = results.get("chrome30-max")
    if cmax:
        # Chrome 的 samples 用 idle30/idle60/... 标注，直接按样本字典汇总。
        m = {}
        for label in ["baseline", "opened30", "idle30", "idle60", "idle90", "idle120", "idle150", "after-restore"]:
            if label in cmax["samples"]:
                m[label] = {"footprint_mb": cmax["samples"][label]["footprint_mb"],
                            "procs": cmax["samples"][label]["procs"]}
        mac["chrome30-max"] = {
            "samples_footprint_mb": m,
            "tabs_after_idle": cmax.get("tabs_after_idle"),
            "restore_p50_s": cmax.get("restore_p50_s"),
            "pref_performance_tuning": cmax.get("pref_performance_tuning"),
        }
    cdef = results.get("chrome30-default")
    if cdef:
        m = {label: {"footprint_mb": cdef["samples"][label]["footprint_mb"]}
             for label in ["baseline", "opened30", "idle150", "after-restore"]
             if label in cdef["samples"]}
        mac["chrome30-default"] = {"samples_footprint_mb": m,
                                   "tabs_after_idle": cdef.get("tabs_after_idle")}
    crun = results.get("chrome-runaway")
    if crun:
        s = crun["samples"]
        fg = s["fg70"]["footprint_mb"]
        hid = s["hidden200"]["footprint_mb"]
        mac["chrome_runaway_memory_saver_max"] = {
            "baseline_footprint_mb": s["baseline"]["footprint_mb"],
            "fg70_footprint_mb": fg,
            "hidden200_footprint_mb": hid,
            "reclaim_ratio": round(1 - hid / fg, 3) if fg else None,
            "tabs_after_hide": crun.get("tabs"),
        }
    return mac


def write_baseline(results, meta):
    try:
        base = json.load(open(BASELINE))
    except Exception:
        base = {}
    base["macos"] = build_baseline_macos(results, meta)
    json.dump(base, open(BASELINE, "w"), indent=1, ensure_ascii=False)
    print("== baseline.json macos section updated ==", flush=True)


def main():
    global CAFFEINATE
    args = sys.argv[1:]
    write_base = "--write-baseline" in args
    phases = [a for a in args if not a.startswith("--")] or [
        "idle", "pinea30", "pinea-runaway", "chrome30-max"]
    meta = env_meta()
    print(f"Pinea macOS bench | {meta['machine']} | {meta['engines']}", flush=True)
    print(f"power: {meta['power_line']}", flush=True)
    if meta["power_state"] != "AC Power":
        print("WARN: 当前未接电源（Battery Power），macOS 可能降频/降功耗，"
              "正式数字请插电后复跑；本次结果会在 baseline 的 power_state 注明", flush=True)
    print(f"pinea={PINEA_BIN}\nchrome={CHROME_BIN}\nout={ROOT}", flush=True)
    # 自动阻止屏幕/系统空闲休眠（跑分期间保持唤醒）；结束时随本进程退出。
    try:
        CAFFEINATE = subprocess.Popen(["caffeinate", "-d", "-i", "-w", str(os.getpid())])
    except Exception:
        CAFFEINATE = None
    try:
        start_server()
        for ph in phases:
            print(f"===== phase {ph} {time.strftime('%H:%M:%S')} =====", flush=True)
            if ph == "idle":
                scenario_idle()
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
        checks = check_results(results)
        failed = 0
        for ok, msg in checks:
            print(f"  [{'PASS' if ok else 'FAIL'}] {msg}", flush=True)
            failed += 0 if ok else 1
        if checks:
            print(f"CHECKS: {len(checks) - failed}/{len(checks)} passed", flush=True)
        if write_base:
            write_baseline(results, meta)
        return 1 if failed else 0
    finally:
        if CAFFEINATE and CAFFEINATE.poll() is None:
            CAFFEINATE.terminate()


if __name__ == "__main__":
    sys.exit(main())
