# 资源回归基准 / Resource regression benchmark

GC、预算、标签回收相关改动后复跑三场景，确认资源机制没有退化。
Run the three scenarios after any GC / budget / tab-reclamation change.

## 口径 / Scope

- Linux + WebKitGTK + Xvfb 口径（`bench.py`），只验证机制与相对量级。产品平台是
  Windows WebView2 / macOS WKWebView，**本基准数字不能用于对外宣传**，
  双平台真机数字另测。
- macOS 真机口径（`bench_mac.py`）：内存为进程 `phys_footprint`
  （`proc_pid_rusage` RUSAGE_INFO_V4，活动监视器「内存」同口径），CPU 为
  user+system 纳秒差分（100% = 1 核）。WKWebView 的 XPC 子进程挂在 launchd
  下，按启动前基线差分归属（与 `src/rust/gc.rs` 的 `capture_baseline` 同口径）；
  Chrome 按 `.app` 包内可执行路径归属。Pinea 用 HOME 指向 `bench/out-mac/data-*/home`
  隔离数据目录；WebKit 站点存储仍走系统默认路径。
- Linux 内存为进程树 PSS（`/proc/<pid>/smaps_rollup`），CPU 为进程树 ticks 差分
  （100% = 1 核）。测试页为本地确定性页面，不依赖外网。
- 松针设置加速：`loaded_cap=7`（默认）、`warm_min=1`、`cold_min=2`
  （默认 3/15）；Chrome Memory Saver 最高档同样加速到 2 分钟丢弃
  （`state=2, aggressiveness=2, time_before_discard_in_minutes=2`，写入
  Local State 并在运行后校验保留）。加速只改等待时间，不改机制。

## 运行 / Run

```bash
# E2E 驱动只在 debug_assertions 下编译，正式 release 没有；
# 用 release 优化 + debug_assertions 构建，内存数字才可比。
RUSTFLAGS="-C debug-assertions=on" cargo build --release --locked --manifest-path src/Cargo.toml

python3 bench/bench.py pinea30 pinea-runaway chrome30-max
```

- 环境变量：`PINEA_BIN`（默认 `target/release/pinea`）、`CHROME_BIN`
  （默认 `google-chrome-stable`）、`BENCH_OUT`（默认 `bench/out/`）、
  `BENCH_DISPLAY`（默认 `:99`，无 Xvfb 时脚本自动拉起）、
  `IDLE_STEPS`（chrome30 闲置采样步数，默认 5×30s）。
- 结果写 `BENCH_OUT`：`results.json`、`samples.csv`、`beacons.log`、
  各场景日志。结束时按阈值自检，退出码 0 通过、1 有阈值未过。
- 可选场景：`chrome30-default`（Chrome 默认配置）、`chrome-runaway`
  （Chrome 最高档失控对照）；macOS 下两者也均可用（本轮正式基线含
  `chrome-runaway`，未跑 `chrome30-default`）。

### macOS 真机 / Mac real machine

```bash
RUSTFLAGS="-C debug-assertions=on" cargo build --release --locked --manifest-path src/Cargo.toml
python3 bench/bench_mac.py idle pinea30 pinea-runaway chrome30-max --write-baseline
```

- 跑前：退出 Chrome 与松针，插电（脚本检测到电池供电会告警并记入
  `baseline.json` 的 `power_state`），关重负载；脚本启动期间自动用
  `caffeinate -d -i` 阻止屏幕与系统空闲休眠。先单跑 `idle` 可验证脚本本身。
- 场景：`idle`（0 标签 60s 稳态 CPU，拆主进程 / 外壳 UI 渲染进程 / 其他
  helper）、`pinea30`、`pinea-runaway`、`chrome30-max`（与 Linux 同页集与
  Memory Saver 最高档 pref：Local State `performance_tuning.high_efficiency_mode`
  `state=2, aggressiveness=2, time_before_discard_in_minutes=2`）、
  `chrome-runaway`（与 `pinea-runaway` 同页集，Chrome 最高档失控对照）。
  macOS 默认
  不路由 `127.0.0.0/8`，30 个源改用 `h1.localhost` … `h30.localhost`（系统
  解析到回环，仍是 30 个独立 site/origin），Chrome 同口径；服务端同时监听
  IPv4/IPv6 回环。`pinea30` 的外壳 JS 把每次冷恢复激活时间戳经
  `update_settings` 写入 SQLite（WKWebView 拦截 `pinea://` 到
  `http://127.0.0.1` 的 fetch），结合页面重载 beacon 得到单标签恢复延迟与 p50。
- 环境变量：`PINEA_BIN`（默认 `src/target/release/pinea`）、`CHROME_BIN`
  （默认 `/Applications/Google Chrome.app/Contents/MacOS/Google Chrome`）、
  `BENCH_OUT`（默认 `bench/out-mac/`）、`BENCH_PORT`（默认 8931，避免与本机
  服务冲突）、`IDLE_STEPS`（chrome30 闲置采样步数，默认 5×30s）。
- 结果写 `BENCH_OUT`：`results.json`、`meta.json`、`samples.csv`、
  `beacons.log`、各场景日志；`--write-baseline` 将摘要并入
  `bench/baseline.json` 的 `macos` 段。退出码 0 通过、1 有阈值未过。
- Chrome 与 Linux 口径一致带 `--no-sandbox`（嵌套沙盒环境下 Chrome 自带沙盒
  无法初始化会崩溃循环；正常终端里可去掉，但为跨平台同口径保留）。Chrome 的
  Tab 恢复延迟按「activate → 该页重载 beacon」计时，未丢弃时不产生新 beacon
  记 `null`。
- macOS 阈值（镜像 Linux 判定 + P0-4 判定标准）：`idle` 合计 CPU <5% 单核、
  主进程 <1%；`pinea30` loaded ≤ cap、面板 `total_mb` 与外部 footprint 偏差
  ≤10%、恢复峰值 ≤ 闲置 ×1.30、冷恢复 p50 <2.5s；`pinea-runaway` 隐藏后
  footprint ≤ 前台 ×0.45（回收 ≥55%）、loaded ≤2；`chrome30-max` pref 保留且
  松针闲置 footprint < Chrome 最高档闲置 footprint；`chrome-runaway`
  （与 `pinea-runaway` 同跑时）松针回收率 > Chrome 最高档同场景回收率。
  改阈值须附实测依据。
- `pinea30` 首个 summary 在启动 12s 后取（跨过 8s tick）：v1.2.0 启动初始化
  慢于首个 4s tick，6s 时面板仍是未涨满的主进程读数，与同刻外部 footprint
  偏差 26%（采样时序，非记账口径）；12s 后四阶段偏差 ≤0.3%（2026-12-31）。

### Windows 真机 / Windows real machine

```powershell
RUSTFLAGS="-C debug-assertions=on" cargo build --release --locked --manifest-path src/Cargo.toml
python bench/bench_win.py idle pinea30 pinea-runaway chrome30-max --write-baseline
```

- 环境依赖：Python 3 + `psutil`（`pip install psutil`）。跑前退出松针与 Chrome。
- 真实桌面复核闲置 CPU：`python bench/bench_win.py idle-attach`。不改动正在运行的
  松针，附着到唯一的 `pinea.exe`（含其 WebView2 子孙）按同样口径采样 0 标签静置
  60s，分角色输出 CPU%，结果写 `bench/out-win/attach/idle-attach-*.json`。用于排除
  自动化会话 `--no-sandbox` 对闲置 CPU 的影响；要求只保留一个松针实例且 60s 内
  不操作。
- 口径：内存为进程树 **USS**（`memory_full_info().uss`，私有工作集等价，单位 MB），
  同时记录 RSS（工作集含共享页）与 private（提交）供参考；CPU 为
  `cpu_times()` user+system 秒差分（100% = 1 核）。WebView2 子进程按「主进程
  子孙 + 命令行含隔离数据目录的 `msedgewebview2.exe` 及其子孙」归属；Chrome 按
  本次启动进程的子孙归属。
- 数据目录隔离：子进程 `APPDATA` / `LOCALAPPDATA` 分别指向
  `bench/out-win/data-<name>/appdata` 与 `.../localappdata`（松针数据目录读
  `APPDATA`，WebView2 profile 走 `LOCALAPPDATA\cn.zhangjh.pinea\EBWebView`）。
- 30 个源用 `127.0.0.1` … `127.0.0.30`（Windows 路由整个 `127.0.0.0/8`）；
  冷恢复计时由外壳 JS 经 `update_settings` 写入 SQLite（同 macOS 做法）。
- 沙箱环境：松针经 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--no-sandbox` 启动
  WebView2，Chrome 带 `--no-sandbox`（与 Linux/macOS 基准同口径；嵌套沙箱下
  WebView2 的 Chromium 沙箱无法拉起，controller 回调不返回）。其余渲染参数默认
  （保留 GPU 进程）。
- 结果写 `BENCH_OUT`（默认 `bench/out-win/`）：`results.json`、`meta.json`、
  `samples.csv`、`beacons.log`、各场景日志；`--write-baseline` 写入
  `bench/baseline.json` 的 `windows` 段。阈值与 macOS 相同（内存字段用 USS），
  例外：恢复峰值按 `≤ max(idle150, opened30) × 1.30` 判定——Windows 温存冻结
  （`TrySuspendAsync`）会把 idle150 压低到 opened30 的一半左右（2026-12-28 实测
  352.4 vs 706.2MB），以两者较大值为基准；改阈值依据见报告 §三。

## 三场景 / Scenarios

| 场景 | 内容 | 关键读数 |
|---|---|---|
| `idle` | 松针 0 标签启动后 60s 稳态（`bench_mac.py` / `bench_win.py`） | 总 CPU%、主进程 / 外壳 UI 渲染 / 其他 helper 分项 |
| `pinea30` | 30 个重型标签（32MB 堆 + 3000 DOM，30 个 loopback 源）打开、闲置 150s、逐个恢复冷标签 | 各阶段 footprint/PSS、loaded/cold、面板 total_mb、恢复峰值、恢复 p50 |
| `pinea-runaway` | 1 个失控页（25MB/s 泄漏至 900MB + rAF/定时器忙等）+ 10 个轻标签，前台 70s 后切走隐藏 200s | 前台/隐藏 footprint/PSS、回收率、隐藏后 loaded |
| `chrome-runaway`（可选） | 同 pinea-runaway 页集，Chrome Memory Saver 最高档 | 前台/隐藏 footprint、回收率（与松针同机对照） |
| `chrome30-max` | 同 pinea30 页集，Chrome Memory Saver 最高档 | 闲置 footprint/PSS 对照、pref 是否保留、恢复 p50 |

## 阈值 / Thresholds

比例阈值，跨机器可比；绝对参考数字见 `baseline.json`。

- `pinea30`：各阶段 loaded ≤ cap；面板 total_mb 与外部 PSS 偏差 ≤10%；
  恢复期 tick 峰值 ≤ 闲置 PSS ×1.30。
- `pinea-runaway`：隐藏 200s 后 PSS ≤ 前台 ×0.45（回收 ≥55%）；
  隐藏后 loaded ≤2。
- `chrome30-max`（与 pinea30 同跑时）：Memory Saver pref 保留；
  松针闲置 PSS < Chrome 闲置 PSS。

阈值由 2026-12-25 dev1 实测校准：修复前数据（面板高估 73–80%、
恢复峰值 +75%）会被上述阈值判失败，修复后（偏差 <0.2%、峰值 +5.7%）
通过。改阈值须附实测依据，不许为过检放宽。

## 基线 / Baseline

`baseline.json` 为 2026-12-25 dev1（Debian 13，4 vCPU / 8GB，Xvfb
1440x900，WebKitGTK 2.54.5，Chrome 158）参考值，含 P0 修复
（PR #32）前后对照。单次运行、无置信区间；量级差异可信，
几个百分点的差异不下结论。顶层键为 Linux 口径；`macos` 段为
2026-12-31 MacBook Air M1 16GB / macOS 27.0.1 / Chrome 159 / v1.2.0 源码插电复测
（`bench_mac.py` 五场景同会话，14 项阈值全过；进度条常驻动画修复后 idle 0.02%、
外壳 0.0%，pinea30 idle150 746.5MB、冷恢复 p50 0.18s；首测 2026-12-26 数据见
`docs/resource-bench-report.md` 对照注），原始样本见 `bench/out-mac/`（不入库）。
两平台数据解读与对比见 `docs/resource-bench-report.md`。
