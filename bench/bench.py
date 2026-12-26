#!/usr/bin/env python3
"""松针 Pinea 资源回归基准（Linux 口径）/ Pinea resource regression benchmark.

确定性本地页面、进程树 PSS 记账、CPU ticks 差分。GC 相关改动后复跑三场景：
  python3 bench/bench.py pinea30 pinea-runaway chrome30-max
可选场景：chrome30-default、chrome-runaway。
结果写 BENCH_OUT（默认 bench/out/）下 results.json / samples.csv / beacons.log，
结束时按阈值自检并以退出码报告（0 通过，1 有阈值未过）。
口径与阈值见 bench/README.md。Linux/WebKitGTK 数字只验机制，不作对外宣传。
Deterministic local pages, PSS process-tree accounting. See bench/README.md.
"""
import csv, json, os, shutil, signal, sqlite3, subprocess, sys, threading, time
import urllib.request, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BENCH_DIR = os.path.dirname(os.path.abspath(__file__))
ROOT = os.environ.get("BENCH_OUT", os.path.join(BENCH_DIR, "out"))
os.makedirs(ROOT, exist_ok=True)
PORT = 8931
PINEA_BIN = os.environ.get(
    "PINEA_BIN",
    os.path.join(BENCH_DIR, "..", "target", "release", "pinea"))
CHROME_BIN = os.environ.get("CHROME_BIN", "google-chrome-stable")
DISPLAY = os.environ.get("BENCH_DISPLAY", ":99")
CLK = os.sysconf("SC_CLK_TCK")
RESULTS = os.path.join(ROOT, "results.json")
beacons = []  # (t, query dict)
beacon_lock = threading.Lock()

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
    def log_message(self, *a): pass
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
            body = HEAVY.format(i=q.get("i", "0"), mb=q.get("mb", "32"), dom=q.get("dom", "3000")).encode()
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

# ---------- process accounting ----------
def tree_pids(root):
    ppid = {}
    for pid in os.listdir("/proc"):
        if not pid.isdigit(): continue
        try:
            with open(f"/proc/{pid}/stat", "rb") as f: data = f.read()
            rparen = data.rindex(b")")
            fields = data[rparen + 2:].split()
            ppid[int(pid)] = int(fields[1])
        except Exception:
            pass
    out, frontier = [], [root]
    while frontier:
        p = frontier.pop()
        if p in out: continue
        out.append(p)
        frontier += [c for c, par in ppid.items() if par == p]
    return out

def proc_mem_cpu(pid):
    pss = rss = 0
    try:
        with open(f"/proc/{pid}/smaps_rollup") as f:
            for line in f:
                if line.startswith("Pss:"): pss = int(line.split()[1])
                elif line.startswith("Rss:"): rss = int(line.split()[1])
    except Exception:
        pass
    cpu = 0
    try:
        with open(f"/proc/{pid}/stat", "rb") as f: data = f.read()
        fields = data[data.rindex(b")") + 2:].split()
        cpu = int(fields[11]) + int(fields[12])  # utime+stime ticks
    except Exception:
        pass
    return pss, rss, cpu

def sample(root, label):
    pids = tree_pids(root)
    pss = rss = cpu = 0
    per = []
    for pid in pids:
        p, r, c = proc_mem_cpu(pid)
        pss += p; rss += r; cpu += c
        if p > 20 * 1024:
            try: cmd = open(f"/proc/{pid}/cmdline", "rb").read().replace(b"\0", b" ").decode(errors="replace")[:110]
            except Exception: cmd = "?"
            per.append((round(p / 1024), pid, cmd))
    per.sort(reverse=True)
    s = {"t": round(time.time(), 3), "label": label, "pss_mb": round(pss / 1024, 1),
         "rss_mb": round(rss / 1024, 1), "procs": len(pids), "cpu_ticks": cpu,
         "top": per[:6]}
    with open(os.path.join(ROOT, "samples.csv"), "a", newline="") as f:
        csv.writer(f).writerow([s["t"], label, s["pss_mb"], s["rss_mb"], s["procs"], cpu])
    print(f"[{label}] PSS={s['pss_mb']}MB RSS={s['rss_mb']}MB procs={len(pids)} top={per[:3]}", flush=True)
    return s

def cpu_pct(a, b):
    dt = b["t"] - a["t"]
    if dt <= 0: return None
    return round((b["cpu_ticks"] - a["cpu_ticks"]) / CLK / dt * 100, 1)

def save_result(key, data):
    allr = {}
    if os.path.exists(RESULTS):
        try: allr = json.load(open(RESULTS))
        except Exception: pass
    allr[key] = data
    json.dump(allr, open(RESULTS, "w"), indent=1, ensure_ascii=False)
    print(f"== saved {key} ==", flush=True)

def wait_beacons(ev, count, timeout=120):
    t0 = time.time()
    while time.time() - t0 < timeout:
        with beacon_lock:
            n = sum(1 for _, _, q in beacons if q.get("ev") == ev)
        if n >= count: return n, round(time.time() - t0, 1)
        time.sleep(0.5)
    return n, round(time.time() - t0, 1)

def beacon_count(ev):
    with beacon_lock:
        return sum(1 for _, _, q in beacons if q.get("ev") == ev)

# ---------- Pinea ----------
def pinea_env(datadir, script):
    env = dict(os.environ)
    env["DISPLAY"] = DISPLAY
    env["XDG_DATA_HOME"] = datadir
    env["XDG_CACHE_HOME"] = datadir + "-cache"
    env["PINEA_E2E"] = script
    for k,v in os.environ.items():
        if k.startswith("WEBKIT_") or k.startswith("LIBGL_"):
            env[k]=v
    return env

def seed_pinea_settings(datadir, settings):
    d = os.path.join(datadir, "cn.zhangjh.pinea")
    os.makedirs(d, exist_ok=True)
    conn = sqlite3.connect(os.path.join(d, "pinea.db"))
    conn.execute("CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    for k, v in settings.items():
        conn.execute("INSERT OR REPLACE INTO settings VALUES (?,?)", (k, str(v)))
    conn.commit(); conn.close()

def run_pinea(name, script_lines, settings, phases):
    """phases: list of (marker_substring_in_stdout, label) sampled when seen;
    plus periodic sampling handled by caller via markers. Returns (samples, stdout_lines)."""
    datadir = os.path.join(ROOT, f"data-{name}")
    shutil.rmtree(datadir, ignore_errors=True)
    shutil.rmtree(datadir + "-cache", ignore_errors=True)
    seed_pinea_settings(datadir, settings)
    script = os.path.join(ROOT, f"e2e-{name}.txt")
    open(script, "w").write("\n".join(script_lines) + "\n")
    log = open(os.path.join(ROOT, f"pinea-{name}.log"), "w")
    proc = subprocess.Popen([PINEA_BIN], env=pinea_env(datadir, script),
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    stop_tick = threading.Event()
    ticks = []
    def ticker():
        while not stop_tick.wait(10):
            if proc.poll() is None:
                ticks.append(sample(proc.pid, f"{name}:tick"))
    threading.Thread(target=ticker, daemon=True).start()
    samples, lines = {}, []
    pending = list(phases)  # labels for successive E2E_SUMMARY lines
    deadline = time.time() + 1800
    for line in proc.stdout:
        line = line.rstrip()
        log.write(line + "\n"); log.flush()
        lines.append((round(time.time(), 3), line))
        if "E2E_SUMMARY" in line or "E2E_DONE" in line:
            print(f"  {line[:200]}", flush=True)
        if "E2E_SUMMARY" in line and pending:
            label = pending.pop(0)
            samples[label] = sample(proc.pid, f"{name}:{label}")
        if "E2E_DONE" in line:
            break
        if time.time() > deadline:
            print("  deadline hit", flush=True); break
    stop_tick.set()
    time.sleep(2)
    samples["final"] = sample(proc.pid, f"{name}:final")
    proc.terminate()
    try: proc.wait(timeout=10)
    except Exception: proc.kill()
    log.close()
    samples["ticks"] = [
        {"t": t["t"], "pss_mb": t["pss_mb"], "procs": t["procs"]} for t in ticks]
    return samples, lines

def pinea30():
    # settings accelerated: warm 1min, cold 2min, cap default 7
    lines = ["wait 6000", "summary"]
    for i in range(1, 31):
        lines.append(f"open http://127.0.0.{i}:{PORT}/heavy?i={i}&mb=32&dom=3000")
        lines.append("wait 800")
    lines += ["wait 25000", "summary",          # after open+settle
              "wait 150000", "summary"]          # idle > cold_min(2min)
    # cold restore: shell JS activates each cold node sequentially, beacons timing
    js = ("js (async()=>{const inv=window.__PINEA__.invoke;"
          "const snap=await inv('get_snapshot',{});"
          "const nodes=snap.groups.flatMap(g=>g.nodes).filter(n=>n.state==='cold');"
          "await fetch('http://127.0.0.1:%d/log?ev=restore-start&n='+nodes.length,{mode:'no-cors'}).catch(()=>{});"
          "for(const n of nodes){const t0=Date.now();"
          "await fetch('http://127.0.0.1:%d/log?ev=restore-one&url='+encodeURIComponent(n.url),{mode:'no-cors'}).catch(()=>{});"
          "await inv('activate_tab',{id:n.id});"
          "await new Promise(r=>setTimeout(r,2500));}"
          "await fetch('http://127.0.0.1:%d/log?ev=restore-done',{mode:'no-cors'}).catch(()=>{});})()") % (PORT, PORT, PORT)
    lines += [js, "wait 90000", "summary"]
    samples, out = run_pinea("pinea30", lines,
        {"loaded_cap": 7, "warm_min": 1, "cold_min": 2},
        ["baseline", "opened30", "idle150", "after-restore"])
    # summaries in order
    sums = [l for _, l in out if "E2E_SUMMARY" in l]
    save_result("pinea30", {"samples": samples, "summaries": sums})

def pinea_runaway():
    lines = ["wait 6000", "summary",
             f"open http://127.0.0.1:{PORT}/runaway?cap=900&rate=25"]
    for i in range(1, 11):
        lines.append(f"open http://127.0.0.{i+1}:{PORT}/light?i={i}")
        lines.append("wait 500")
    # re-activate runaway (first node) via JS, foreground 70s (leak grows), then hide it
    act = ("js (async()=>{const inv=window.__PINEA__.invoke;const snap=await inv('get_snapshot',{});"
           "const n=snap.groups.flatMap(g=>g.nodes).find(n=>n.url.includes('runaway'));"
           "await inv('activate_tab',{id:n.id});})()")
    hide = ("js (async()=>{const inv=window.__PINEA__.invoke;const snap=await inv('get_snapshot',{});"
            "const n=snap.groups.flatMap(g=>g.nodes).find(n=>n.url.includes('light'));"
            "await inv('activate_tab',{id:n.id});"
            "await fetch('http://127.0.0.1:%d/log?ev=runaway-hidden',{mode:'no-cors'}).catch(()=>{});})()") % PORT
    lines += [act, "wait 70000", "summary", hide, "wait 200000", "summary"]
    samples, out = run_pinea("pinea-runaway", lines,
        {"loaded_cap": 7, "warm_min": 1, "cold_min": 2},
        ["baseline", "fg70", "hidden200"])
    sums = [l for _, l in out if "E2E_SUMMARY" in l]
    save_result("pinea-runaway", {"samples": samples, "summaries": sums})

# ---------- Chrome ----------
def chrome_launch(name, prefs_extra):
    datadir = os.path.join(ROOT, f"data-{name}")
    shutil.rmtree(datadir, ignore_errors=True)
    prof = os.path.join(datadir, "Default")
    os.makedirs(prof)
    prefs = {"session": {"restore_on_startup": 5},
             "profile": {"exit_type": "Normal", "exited_cleanly": True},
             "browser": {"check_default_browser": False}}
    prefs.update(prefs_extra)
    json.dump(prefs, open(os.path.join(prof, "Preferences"), "w"))
    # performance_tuning.* are Local State prefs in Chrome, not profile prefs
    if "performance_tuning" in prefs_extra:
        json.dump({"performance_tuning": prefs_extra["performance_tuning"]},
                  open(os.path.join(datadir, "Local State"), "w"))
    env = dict(os.environ); env["DISPLAY"] = DISPLAY
    proc = subprocess.Popen(
        [CHROME_BIN, "--no-sandbox", "--disable-dev-shm-usage",
         "--no-first-run", "--no-default-browser-check", "--disable-extensions",
         f"--user-data-dir={datadir}", "--remote-debugging-port=9222",
         "--window-size=1440,900", "about:blank"],
        env=env, stdout=open(os.path.join(ROOT, f"chrome-{name}.log"), "w"),
        stderr=subprocess.STDOUT)
    for _ in range(60):
        try:
            urllib.request.urlopen("http://127.0.0.1:9222/json/version", timeout=2)
            break
        except Exception:
            time.sleep(0.5)
    return proc, datadir

def cdp_new(url):
    req = urllib.request.Request(
        "http://127.0.0.1:9222/json/new?" + urllib.parse.quote(url, safe=""),
        method="PUT")
    return json.load(urllib.request.urlopen(req, timeout=10))

def cdp_list():
    return json.load(urllib.request.urlopen("http://127.0.0.1:9222/json/list", timeout=10))

def cdp_activate(tid):
    urllib.request.urlopen(f"http://127.0.0.1:9222/json/activate/{tid}", timeout=10).read()

def chrome_kill(proc):
    proc.terminate()
    try: proc.wait(timeout=10)
    except Exception:
        proc.kill()

def chrome30(name, prefs):
    proc, datadir = chrome_launch(name, prefs)
    samples = {}
    time.sleep(6)
    samples["baseline"] = sample(proc.pid, f"{name}:baseline")
    ids = []
    for i in range(1, 31):
        t = cdp_new(f"http://127.0.0.{i}:{PORT}/heavy?i={i}&mb=32&dom=3000")
        ids.append(t["id"])
        time.sleep(0.8)
    n, dt = wait_beacons("heavy-loaded", beacon_count("heavy-loaded"), timeout=5)
    time.sleep(25)
    samples["opened"] = sample(proc.pid, f"{name}:opened30")
    print(f"  tabs listed: {len([t for t in cdp_list() if t['type']=='page'])}", flush=True)
    # idle 150s with periodic samples
    for k in range(int(os.environ.get('IDLE_STEPS','5'))):
        time.sleep(30)
        samples[f"idle{(k+1)*30}"] = sample(proc.pid, f"{name}:idle{(k+1)*30}")
    tabs = [t for t in cdp_list() if t["type"] == "page"]
    print(f"  after idle tabs listed: {len(tabs)} titles={[t['title'] for t in tabs][:5]}", flush=True)
    # restore timing: activate each tab, beacon delta
    restore = []
    before = beacon_count("heavy-loaded")
    for tid in ids:
        t0 = time.time()
        cdp_activate(tid)
        time.sleep(2.5)
        restore.append(round(time.time() - t0, 2))
    samples["after-restore"] = sample(proc.pid, f"{name}:after-restore")
    pref_after = {}
    try:
        p = json.load(open(os.path.join(datadir, "Local State")))
        pref_after = p.get("performance_tuning", {})
    except Exception as e:
        pref_after = {"err": str(e)}
    chrome_kill(proc)
    save_result(name, {"samples": samples, "pref_performance_tuning": pref_after,
                       "tabs_after_idle": len(tabs)})

def chrome_runaway():
    prefs = {"performance_tuning": {"high_efficiency_mode":
             {"state": 2, "aggressiveness": 2, "time_before_discard_in_minutes": 2}}}
    proc, datadir = chrome_launch("chrome-runaway", prefs)
    samples = {}
    time.sleep(6)
    samples["baseline"] = sample(proc.pid, "chrome-runaway:baseline")
    rw = cdp_new(f"http://127.0.0.1:{PORT}/runaway?cap=900&rate=25")
    light_ids = []
    for i in range(1, 11):
        t = cdp_new(f"http://127.0.0.{i+1}:{PORT}/light?i={i}")
        light_ids.append(t["id"]); time.sleep(0.5)
    cdp_activate(rw["id"])
    for k in range(7):
        time.sleep(10)
        samples[f"fg{(k+1)*10}"] = sample(proc.pid, f"chrome-runaway:fg{(k+1)*10}")
    cdp_activate(light_ids[0])
    print("  runaway hidden", flush=True)
    for k in range(10):
        time.sleep(20)
        samples[f"hidden{(k+1)*20}"] = sample(proc.pid, f"chrome-runaway:hidden{(k+1)*20}")
    tabs = [t for t in cdp_list() if t["type"] == "page"]
    chrome_kill(proc)
    save_result("chrome-runaway", {"samples": samples, "tabs": len(tabs)})


# ---------- regression checks ----------
import re

def parse_summaries(lines):
    out = []
    for line in lines:
        m = dict(re.findall(r"(loaded|live|warm|cold|archived|total_mb|cap)=(\d+)", line))
        if m:
            out.append({k: int(v) for k, v in m.items()})
    return out

def check_results(results):
    """Thresholds are ratio-based so they travel across machines; absolute
    reference numbers live in baseline.json. Returns list of (ok, message)."""
    checks = []
    def add(ok, msg):
        checks.append((bool(ok), msg))

    p30 = results.get("pinea30")
    if p30:
        sums = parse_summaries(p30.get("summaries", []))
        samples = p30["samples"]
        cap = sums[0]["cap"] if sums else 7
        add(sums and all(x["loaded"] <= cap for x in sums),
            f"pinea30 loaded <= cap({cap}) at every phase: {[x['loaded'] for x in sums]}")
        # panel total_mb vs external PSS per phase, in summary order
        phases = ["baseline", "opened30", "idle150", "after-restore"]
        for phase, summ in zip(phases, sums):
            pss = samples[phase]["pss_mb"]
            dev = abs(summ["total_mb"] - pss) / pss if pss else 1
            add(dev <= 0.10,
                f"pinea30 {phase} panel {summ['total_mb']}MB vs PSS {pss}MB dev {dev:.1%} <= 10%")
        idle = samples["idle150"]["pss_mb"]
        peak = max([t["pss_mb"] for t in samples.get("ticks", [])] + [idle])
        add(peak <= idle * 1.30,
            f"pinea30 restore peak {peak}MB <= idle150 {idle}MB * 1.30")
    rw = results.get("pinea-runaway")
    if rw:
        samples = rw["samples"]
        fg, hidden = samples["fg70"]["pss_mb"], samples["hidden200"]["pss_mb"]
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
        p_idle = p30["samples"]["idle150"]["pss_mb"]
        c_idle = cmax["samples"]["idle150"]["pss_mb"]
        add(p_idle < c_idle,
            f"pinea30 idle150 {p_idle}MB < chrome30-max idle150 {c_idle}MB")
    return checks

def main():
    start_server()
    # Xvfb
    if subprocess.run(["pgrep", "-x", "Xvfb"], capture_output=True).returncode != 0:
        subprocess.Popen(["Xvfb", DISPLAY, "-screen", "0", "1440x900x24", "-nolisten", "tcp"])
        time.sleep(2)
    phases = sys.argv[1:] or ["pinea30"]
    for ph in phases:
        print(f"===== phase {ph} {time.strftime('%H:%M:%S')} =====", flush=True)
        if ph == "pinea30": pinea30()
        elif ph == "pinea-runaway": pinea_runaway()
        elif ph == "chrome30-default": chrome30("chrome30-default", {})
        elif ph == "chrome30-max":
            chrome30("chrome30-max", {"performance_tuning": {"high_efficiency_mode":
                     {"state": 2, "aggressiveness": 2, "time_before_discard_in_minutes": 2}}})
        elif ph == "chrome-runaway": chrome_runaway()
        else: print("unknown phase", ph)
    print("ALL DONE", flush=True)
    results = json.load(open(RESULTS)) if os.path.exists(RESULTS) else {}
    checks = check_results(results)
    failed = 0
    for ok, msg in checks:
        print(f"  [{'PASS' if ok else 'FAIL'}] {msg}", flush=True)
        failed += 0 if ok else 1
    if checks:
        print(f"CHECKS: {len(checks) - failed}/{len(checks)} passed", flush=True)
    return 1 if failed else 0

if __name__ == "__main__":
    sys.exit(main())
