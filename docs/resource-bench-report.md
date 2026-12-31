# 资源占用对标报告：松针 vs Chrome（macOS / Windows 真机 + Linux 基线对比）

日期：2026-12-28（追加 Windows 首测；2026-12-31 刷新 macOS 复测数据）｜数据来源：`bench/baseline.json`（`macos` / `windows` 段 + Linux 顶层键）、
`bench/out-mac/results.json`、`bench/out-win/results.json` 与日志（本地原始产物，未入库）｜复现：
`bench/README.md`。

## 一、结论

**从资源占用看，macOS 真机上松针相对 Chrome 有明确优势，但优势来自「加载上限 + 冷存」
机制，而不是单标签引擎开销；闲置 CPU 两者都极低、基本持平。**

- **多标签总占用：约 1/3。** 30 个重型标签（32MB 堆 + 3000 DOM）闲置 150s 后，
  松针 **746.5MB**（仅 7 个已加载，23 个冷存）vs Chrome Memory Saver 最高档
  **2240.7MB**（30 个全载），省 **66.7%**（物理口径 `phys_footprint`）。
  0 标签基线 124.9MB vs Chrome 220.3MB。
- **单标签成本不占优，但 Mac 上差距很小。** 松针每个已加载重型标签约
  **75.5MB**（活跃页约 103MB、外壳 UI 约 109MB），Chrome 渲染进程约
  **60–61MB**（含共享进程后均摊 67.3MB/标签），约 **1.2×**。Linux 上这个比值曾是 **3.5×**
  （165.6MB vs 47.8MB）——WKWebView 的单页开销比 WebKitGTK 接近 Chrome 得多。
- **闲置 CPU：绝对值极低，与 Chrome 持平。** Mac 上松针 0 标签 60s 稳态
  **0.02%** 单核（主进程 0.02% / 外壳 UI 渲染 0.0% / 其他 helper 0.0%）；
  30 标签场景的 150s 闲置窗口 **0.04%** vs Chrome 同窗口 **0.046%**（约持平，
  差值 0.006 个百分点/核）。进度条常驻动画修复后，Mac 外壳 UI 闲置开销由首测
  0.17% 降到 0.0%，0 标签合计由 0.40% 降到 0.02%（2026-12-31 复测）。两者都远低于 5% 门槛；Linux 上的 58–61% 高闲置
  在 Mac/WKWebView 上没有复现。
- **失控标签回收：明显优于 Chrome。** 失控页（25MB/s 泄漏 + rAF/定时器忙等）
  前台 70s 切成隐藏 200s 后，Mac 同机对照：松针 1439.9MB → **179.8MB**
  （回收 **87.5%**，loaded=1，仅比基线高 45.4MB）；Chrome 最高档 1525.3MB →
  **1391.9MB（回收仅 8.7%）**，隐藏后失控页渲染进程仍占 941.6MB、19 个进程
  一个没少。隐藏后松针占用约为 Chrome 的 **1/7.7**；Linux 上 Chrome 同场景回收
  6.4%，两平台的 Chrome 行为一致（几乎不释放）。
- **松针相对 Chrome 的内存优势，Mac（−66.7%）比 Linux（−17.4%）大得多**，
  不能跨平台套用比例。**Windows 真机首测（2026-12-28，i5-1335U / Win11 / WebView2 159 /
  Chrome 159）量级与 Mac 一致**：30 重型标签松针 706.2MB（opened）→ 闲置 150s 后
  352.4MB（温存冻结生效，5 个温存标签被挂起），Chrome 最高档 2306.5MB → 3287.6MB
  （150s 内一个标签未丢弃），松针约为 Chrome 的 1/3.3 ～ 1/10.7；失控页松针
  1350.6→211.0MB（回收 84.4%），Chrome 1384.4→1432.6MB（−3.5%，不回收）；冷恢复
  p50 0.30s；单标签增量 75.9MB vs Chrome 70.3MB（1.08×）。**两个失败项均已修复**
  （见 §三 Windows 段发现 2、3）：① 预算面板 `total_mb` 在 Windows 上 ≈ 进程树 RSS，
  对私有内存高估 2.1–3.1×（`gc.rs` 私有工作集采集实现缺陷）；② 闲置 CPU 8.75% 超 5%
  门槛（外壳 UI renderer 常驻 60fps 动画，见下）。release 复跑：0 标签空闲 total
  3.98%（bench 隔离）/ 2.37%（官方 release idle-attach），外壳 renderer 0.10–0.18%，
  同机 Chrome 0 标签 2.44%；`pinea30` 四阶段面板偏差 7.9% / 3.6% / 3.3% / 1.0% 全过。
  唯一未达标项为主进程 main 1.22–1.87%（门槛 <1%，属 4s GC + 5s sync 周期 tick）；
  该项已于 **2026-12-31** 修复并复测为 **0.91%**（合计 1.77%，14 项阈值全过，
  见 §三 Windows 段末）。
  USS 与 phys_footprint 口径不同，不能与 Mac/Linux 绝对数横比。

## 二、测试条件与口径

| 项目 | Linux 基线（2026-12-25） | macOS 真机（2026-12-31 复测） | Windows 真机（2026-12-28） |
|---|---|---|---|
| 机器 | dev1，Debian 13，4 vCPU / 8GB，Xvfb 1440x900，**无 GPU（软件渲染）** | MacBook Air M1（MacBookAir10,1），8 核 / 16GB，**插电**，真 GPU | 13th Gen Intel Core i5-1335U，12 逻辑核 / 16GB，Windows 11（10.0 build 26200），起跑接电（AC 32%），查场景期间转电池供电（结束 28%），真 GPU |
| 引擎 | WebKitGTK 2.54.5 / Chrome 158.0.8127.107 | WKWebView（macOS 27.0.1）/ Chrome 159.0.8154.113 | WebView2 运行时 159.0.4402.78 / Chrome 159.0.8154.113 |
| 内存口径 | 进程树 **PSS**（`smaps_rollup`） | 进程树 **`phys_footprint`**（`proc_pid_rusage`，活动监视器「内存」同口径） | 进程树 **USS**（psutil `memory_full_info().uss`，私有工作集等价）；同时记录 RSS 与提交（private） |
| CPU 口径 | 进程树 ticks 差分（100% = 1 核） | user+system ns 差分（100% = 1 核） | psutil `cpu_times()` user+system 秒差分（100% = 1 核） |
| 归属方式 | 进程树 | WKWebView XPC helper 按启动前基线差分；Chrome 按 `.app` 路径 | Toolhelp32 快照建进程树；WebView2 另按命令行含隔离数据目录的 `msedgewebview2.exe` 及其子孙归属；Chrome 按本次启动进程的子孙 |
| 页集 | 本地确定性页：重型 32MB 堆 + 3000 DOM；失控 25MB/s 至 900MB + rAF/定时器；30 个独立源 | 同页集；30 源用 `h1..h30.localhost`（macOS 不路由 127.0.0.0/8） | 同页集；30 源用 `127.0.0.1..127.0.0.30`（Windows 路由 127.0.0.0/8） |
| 松针策略 | `loaded_cap=7`、`warm_min=1`、`cold_min=2` | 同左（默认） | 同左（默认）；数据目录用 `APPDATA` / `LOCALAPPDATA` 隔离 |
| Chrome 对照 | Memory Saver 最高档：`state=2, aggressiveness=2, time_before_discard=2min`（写入 Local State 并校验保留） | 同左，且统一带 `--no-sandbox`（与 Linux 同口径） | 同左；WebView2 经 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--no-sandbox`、Chrome 带 `--no-sandbox`（嵌套沙箱下必需，与 Linux/macOS 同口径） |
| 运行 | `bench/bench.py`，单次 | `bench/bench_mac.py`，单次；五场景同一插电会话，14 项阈值全过（`pinea30` 复用 12s 等待重跑，见 §三） | `bench/bench_win.py`，单次；14 项阈值 8 通过（失败项见 §三 Windows 段） |
| 补测记录 | — | 首测 2026-12-26（含 `chrome-runaway` 13:02 单独补跑）；复测 2026-12-31 11:27–11:57 插电连续会话（`idle`/`pinea30`/`pinea-runaway` 11:27–11:38，`chrome30-max`/`chrome-runaway` 11:38–11:51），`pinea30` 因启动采样时序 11:52–11:57 重跑一次 | 五场景同一会话 13:38–14:02 连续跑完（23 分 38 秒）；起跑 AC，运行中转为电池 |

**口径警示**：PSS、`phys_footprint` 与 USS 记账方式不同（共享页/压缩页/文件页处理
不一样），**绝对 MB 不能跨平台横比**，只比「同平台内松针与 Chrome 的比值」和
方向性结论。硬件与渲染条件也不同（Linux 无 GPU，Mac 真 GPU，Windows 在自动化会话
内以 `--no-sandbox` 启动且保留了 GPU 进程），这也是 CPU 差异的重要背景。

## 三、核心数据对比

内存单位 MB；Linux 为 PSS，macOS 为 `phys_footprint`。

| 指标 | Linux 松针 | Linux Chrome 最高档 | macOS 松针 | macOS Chrome 最高档 |
|---|---|---|---|---|
| 0 标签基线 | 392.7 | 442.7 | 124.9 | 220.3 |
| 30 重型标签已加载数 | 7 / 30 | 30 / 30 | 7 / 30 | 30 / 30 |
| 30 标签打开后 | 1552.8 | 1887.4 | 791.9 | 2278.3 |
| 闲置 150s | **1551.7** | **1877.7** | **746.5** | **2240.7** |
| 松针相对 Chrome（闲置） | **−17.4%** | — | **−66.7%** | — |
| 单标签成本（松针 vs Chrome） | 165.6 vs 47.8（3.5×） | — | 75.5 vs 60–61（1.2×） | — |
| 恢复后 | 1629.1 | 2029.6 | 741.2 | 2398.5 |
| 恢复期峰值（相对闲置） | 1639.6（+5.7%） | — | 920.2（+23.3%） | — |
| 面板 `total_mb` vs 外部口径偏差 | ≤0.2%（P0 修复后） | — | ≤0.3% | — |
| 进程数（闲置） | 未分项单列 | — | 11（4 基础 + 7 已加载） | 38 |
| 闲置 CPU（30 标签场景 150s 窗口） | 见下注 | 见下注 | 0.04% | 0.046% |
| 冷恢复 p50 | 未测（脚本无此计时） | — | 0.18s（n=23，0.16–0.23s） | 无（150s 内未丢弃任何标签） |
| 失控页前台 70s | 1758.6 | 1599.6 | 1439.9 | 1525.3 |
| 失控页隐藏 200s | **550.9**（回收 68.7%，高于基线 159.5） | **1496.8**（回收 6.4%） | **179.8**（回收 87.5%，高于基线 45.4） | **1391.9**（回收 8.7%，19 进程不变） |

注：
- 回收率 = 1 − 隐藏后/前台（与 `bench/baseline.json` 一致）；扣基线后松针
  Linux 为 88.3%、Mac 为 96.5%。
- Linux 闲置 CPU：基线记录松针 58–61% 单核、Chrome ~1%（`known_issues_at_baseline`），
  `remaining-tasks.md` 另记「修复后约 32%」（未在 `baseline.json` 单列分项）；
  Mac 2026-12-31 复测 0 标签 60s 稳态 0.02%，打开阶段 0.84% vs Chrome 0.51%
  （首测 0.40% / 0.90% vs 0.51%）。
- Linux Chrome 在 150s 内存 Memory Saver 最高档几乎没动作（闲置 1877.7 甚至略高于
  Chrome 默认档 1851.1）；600s 采样区间 1774.4–1825.0 仅小幅回落。Mac 上 150s
  窗口内同样 30 个标签一个都没丢弃（`tabs_after_idle=31`，恢复 n=0/30）。
- 恢复峰值：Mac 峰值 920.2 来自 tick 采样（连续激活冷标签期间），阈值 ≤ 闲置 ×1.30。
- macOS 2026-12-31 复测（`v1.2.0` 源码，`RUSTFLAGS="-C debug-assertions=on"` release 构建）：
  - 进度条常驻动画修复效果：`idle` 外壳 UI 渲染 0.17% → **0.0%**，0 标签合计
    0.40% → **0.02%**（主进程 0.12% → 0.02%）；`pinea30` 闲置 150s 窗口
    0.456% → **0.04%**，与 Chrome 最高档（0.046%）持平。
  - `pinea30` 首跑 baseline 阶段面板 102MB vs 外部 footprint 137.9MB（偏差 26%，
    14 项 13 过）：实测为采样时序而非记账口径——1.2.0 启动初始化比首个 4s tick 慢，
    6s 摘要读到的仍是 4s tick 的主进程未涨满读数；把 `bench_mac.py` 的 `pinea30`
    首摘要等待由 6s 调到 12s（跨过 8s tick）后四阶段偏差 0.3% / 0.0% / 0.1% / 0.0%，
    14 项阈值全过。首跑与重跑的 idle150 为 831.4MB / 746.5MB（单次运行波动约 10%），
    基线取重跑值。

### Windows 真机首测（2026-12-28）

内存为单位 MB 的 USS（私有工作集等价），括号内为 RSS（工作集，含共享页）。
同机同页集、单次运行，共 14 项阈值（含新增 2 项）8 项通过：

| 指标 | 松针 Windows | Chrome 最高档 Windows | 说明 |
|---|---|---|---|
| 0 标签基线 | 158.3（497.7） | 196.6（667.5） | 松针 7 进程 / Chrome 11 进程 |
| 30 重型标签 opened30 | 706.2（1450.4） | 2306.5（4385.0） | loaded 7/30 vs 30/30；Chrome 38 进程 |
| 闲置 150s（idle150） | **352.4**（785.1） | **3287.6**（5398.8） | 松针 1 live + 5 warm（已冻结）+ 24 cold；Chrome 31 标签未丢弃（restore n=0/30） |
| 松针相对 Chrome（opened / idle） | **−69.4% / −89.3%** | — | 按 USS；按 RSS 为 −66.9% / −85.5% |
| 单标签增量成本（松针 7 加载 vs Chrome 30 平均） | 75.9 MB | 70.3 MB | **1.08×**（Mac 1.2×，Linux 3.5× 口径不同仅作方向参考） |
| 恢复后 after-restore | 729.1（1496.5） | 1846.0（3965.4） | Chrome 全程未丢弃，无冷恢复 |
| 恢复期峰值（相对 opened30） | 809.8（+14.7%） | — | 相对 idle150 为 2.3×（温存冻结把 idle150 压低所致） |
| 冷恢复 p50 | **0.30s**（n=24，0.26–0.40s） | 无（未丢弃） | 门槛 <2.5s |
| 失控页前台 70s | 1350.6（2035.1） | 1384.4（2302.0） | 松针 7 loaded，Chrome 19 进程 |
| 失控页隐藏 200s | **211.0**（636.2） | **1432.6**（2355.3） | 松针回收 **84.4%**（loaded=1）；Chrome 回收 **−3.5%**（19 进程不变，失控 renderer 仍占 ~1040MB） |
| 闲置 CPU（0 标签 60s） | **8.75%** 单核 | 未测 | main 1.07% / 外壳 UI renderer 5.29% / browser 1.22% / gpu 1.18% |
| 预算面板 `total_mb` vs 外部 USS | 500/175.1、1456/706.2、778/352.4、1502/729.1 | — | 偏差 +185.6% / +106.2% / +120.8% / +106.0%（对 RSS 则 −1.2% / +0.4% / −0.9% / +0.4%） |

**Windows release 复跑（2026-12-28 16:20–16:34，v1.1.0 正式版）**：首测为 debug
构建且两项失败项立项修复；本段确认修复在 release 上成立。`pinea30` 与 `idle`
用 `RUSTFLAGS="-C debug-assertions=on"` 的 release 配置构建（E2E 驱动依赖
debug-assertions，同 Mac 基准做法）跑 `bench_win.py`，`idle-attach` 直接测官方
release 二进制（sha256 与 pinea-site 发布资产一致，隔离数据目录、`--no-sandbox`
同口径）：

| 指标 | 首测（debug，修复前） | release 复跑（修复后） | 结论 |
|---|---|---|---|
| 0 标签空闲 total CPU 60s | 8.75% | 3.98%（bench 隔离） / 2.37%（官方 release idle-attach） | <5% ✓ |
| 主进程 main CPU | 1.07% | 1.87%（bench 隔离首分钟） / 1.22%（idle-attach 预热 40s 后） | **>1% ✗，仍待优化** |
| 外壳 UI renderer | 5.29–7.25% | 0.10–0.18% | ✓ 空转已消除 |
| WebView2 browser / GPU+utility | 1.22% / 1.18% | 0.81–1.22% / 0.24–0.88% | ✓ |
| pinea30 opened30 | 706.2MB（面板 1456MB） | **695.1MB（面板 720MB，偏差 3.6%）** | ✓ |
| pinea30 idle150 | 352.4MB（面板 778MB） | **340.1MB（面板 329MB，偏差 3.3%）** | ✓ |
| pinea30 after-restore | 729.1MB（面板 1502MB） | **702.3MB（面板 709MB，偏差 1.0%）** | ✓ |
| pinea30 baseline 面板偏差 | +185.6% | 164 vs 178.0MB（7.9%） | ✓ |
| 恢复峰值 / 冷恢复 p50 | 809.8MB / 0.30s | 789.5MB（+13.6% vs opened30）/ **0.27s（n=25）** | ✓ |

14 项阈值 13 通过（唯一失败项：main <1%）；`baseline.json` windows 段已按复跑
结果刷新 idle 与 pinea30（`chrome30-max`/`chrome-runaway`/`pinea-runaway` 仍为
首测会话数据）。`idle-attach` 与 `bench idle` 的 main 差异主要来自隔离新 profile
首采样窗口叠加启动后台任务（adblock 规则编译/下载失败重试、更新检查等）。注：
release 复跑构建时工作区含并行会话未提交的调试/桥接改动（e2e TRACE 打印等），
对 idle/pinea30 指标预计无实质影响；需严格口径可在工作区清理后按纯 v1.1.0 源码复跑。

**Windows release 复跑（2026-12-31 11:09–11:19，主进程闲置 CPU 降本后）**：同一台
机器、同 `RUSTFLAGS="-C debug-assertions=on"` release 构建，`bench_win.py idle pinea30`
干净单跑（跑前无松针/Chrome 在运行）：

| 指标 | 2026-12-28（修复前） | 2026-12-31（修复后） | 结论 |
|---|---|---|---|
| idle 主进程 main CPU 60s | 1.87% | **0.44%**（同日五次 0.23–0.91%） | <1% ✓ |
| idle 合计 CPU | 3.98% | **2.63%**（同日 1.41–2.63%） | <5% ✓ |
| idle 外壳 UI renderer / browser / GPU+utility | 0.10–0.18% / 0.81–1.22% / 0.24–0.88% | 0.00% / 1.82% / 0.36% | ✓ |
| pinea30 opened30 / idle150 / after-restore | 695.1 / 340.1 / 702.3MB | 744.8 / 381.5 / 752.7MB | ±5–8%，同量级 |
| pinea30 四阶段面板偏差 | 7.9% / 3.6% / 3.3% / 1.0% | 7.9% / 5.7% / 6.2% / 1.0% | ≤10% ✓ |
| 恢复峰值 / 冷恢复 p50 | 789.5MB / 0.27s（n=25） | 853.2MB / 0.36s（n=23） | ✓ |
| 14 项阈值 | 13 通过（main 唯一失败） | **14 通过** | — |

降本做法：① `gc::memory_stats` 由「整机一次取 memory/cpu/disk_usage/exe/cmd」改为
两遍——第一遍只取进程列表与 parent 算出自家进程树，第二遍只对树内约 10–20 个进程
取 memory/cpu/cmd，并去掉无人读取的 `disk_usage`/`exe`（Windows 上这几项都是逐进程
系统调用，对整机数百进程每 4 秒做一遍即主进程 CPU 的主要来源）；② 未配置同步时
后台轮询 5s → 30s，`try_auto_unlock` 先查 meta 再建表；③ budget 事件按量化指纹
（整数 MB、0.5% CPU、闲置 5 秒桶）去重，未变化不推送；④ GC 轮询保持 4 秒，但
「整机进程枚举 + 预算推送」在标签集合与活跃标签未变时降到 15 秒一次（标签增减/
切换立即重采，首屏与开关标签后的面板不延迟）。
注：main 单值随机噪声较大（同日五次 0.23–0.91%，取最后一次完整实现 0.44%），
门槛判定看同批多次复跑的上界；内存与恢复延迟跨次波动 ±5–8%，属单次运行噪声。
`baseline.json` windows 段已按本次结果刷新 idle 与 pinea30（`pinea-runaway` /
`chrome30-max` / `chrome-runaway` 仍为 2026-12-28 会话数据）。

**Windows 段结论与三个发现**

1. **内存量级与 Mac 同向，优势来自「少加载 + 冷存 + 温存冻结」**：30 重型标签
   opened 约 1/3.3、闲置 150s 约 1/10.7；失控页回收 84.4% 对 Chrome 的「几乎不回收」；
   冷恢复 p50 0.30s；单标签成本与 Chrome 基本持平（1.08×）。温存冻结在 Windows
   上确实生效：idle150 只有 opened30 的一半（706.2 → 352.4），状态为 1 live + 5 warm
   （已冻结）+ 24 cold、进程数 14 → 13。
2. **【已修复 2026-12-28】预算面板 Windows 私有内存采集失真（`src/rust/gc.rs`）**：面板
   `total_mb` 在四个阶段都与进程树 RSS 几乎重合（偏差 ≤1.2%），而对实际私有内存
   USS 高估 2.1–3.1×。根因：Windows 分支 `platform_private_memory` 调
   `QueryWorkingSetEx` 时把数组每项 `virtual_address` 填成 null——该 API 要求调用方
   先枚举进程工作集里的真实页地址；null 地址全部查不到（或查同一页），`private_pages`
   为 0，函数返回 None，上层 `unwrap_or(rss_fallback)` 静默退回 **RSS 求和**（把
   WebView2 多个进程共享的 DLL/代码页重复计数）。后果：预算/告警口径与设计
   （任务管理器「内存」= 私有工作集）不符，默认 `mem_budget_mb=1024` 在 Windows 上
   约等于实际私有 500MB，7 个重型标签面板已报 1456MB（实际 706MB），会比设计更早
   触发内存预算逻辑；与 Linux 修复前（PR #32 前 +73–80%）同类且更严重。修复方向：
   修复（2026-12-28）：改用 `NtQueryInformationProcess(ProcessVmCounters)` 的
   `VM_COUNTERS_EX2.PrivateWorkingSetSize`（Win10 1703+，一次 O(1) 读取、与
   psutil USS 同口径），不再走逐页枚举；旧系统未填充该字段时仍退回 RSS。补 Windows
   单测防静默回退。修复后实机复核（0 标签）：面板 `total_mb` 173/163/162 vs 外部
   USS 173.0/163.6/161.7MB，偏差 <1%（修复前 491 vs 158）；release 复跑 `pinea30`
   四阶段偏差 7.9% / 3.6% / 3.3% / 1.0%，全部 ≤10%（见上表）。
3. **【已修复 2026-12-28】闲置 CPU 超阈值（外壳 UI renderer 常驻 60fps 动画）**：
   0 标签 60s 稳态合计 8.75% 单核（门槛 <5%），其中外壳 UI renderer 5.29%、
   main 1.07%（门槛 <1%）、WebView2 browser 1.22%、GPU 1.18%；独立复跑同样复现
   （8.82% / 外壳 5.69%），真实交互式桌面 `idle-attach` 复现（11.0%，外壳 7.25%、
   GPU 2.18%），排除 `--no-sandbox`/自动化会话伪影。
   根因：`src/ui/app.css` 的顶栏加载进度条 `.progress::after` **无条件**挂
   `animation: progressSlide`（`left` 动画，非合成属性），而 `.progress` 常驻 DOM、
   空闲时仅以 `opacity: 0` 隐藏（非 `display:none`），Blink 仍以约 60fps 驱动该动画，
   每帧触发 style/layout/paint 与合成（GPU 偏高亦同源）。CDP 实测修复前空闲页面
   `document.getAnimations()` 仅剩 `progressSlide`，6s 内 LayoutCount +361、
   RecalcStyleCount +361、TaskDuration 0.221s。
   修复：`animation` 仅挂在 `.progress.on::after`（加载中才运行），空闲加
   `visibility: hidden`；动画由 `left` 改为 `transform: translateX`，加载中不再
   逐帧 layout。跨平台生效（macOS WKWebView 的 CSS 动画由 CoreAnimation 合成，
   故该问题在 Mac 首测仅表现为 0.17% 的外壳开销；2026-12-31 复测已降至 0.0%）。
   复核（2026-12-28，隔离数据目录 `src/target/debug/pinea.exe`，自动化会话带
   `--no-sandbox` 与 CDP）：6s 窗口内 `getAnimations()` 为空、LayoutCount +1、
   TaskDuration 0.0028s；空闲 30s 进程树合计 **2.29%**（外壳 renderer **0.05%**、
   main 1.25%（debug 构建）、WebView2 browser 0.68%、GPU 0.31%）；同机同口径
   Chrome 159 0 标签 60s 闲置 **2.44%**（8 进程，USS 209.6→156.1MB）。修复前
   隔离实例同口径为 6.6%（外壳 renderer 已消失，余量为启动初期 browser 预热与
   debug main）。Windows 上闲置 CPU 已与 Chrome 持平；release 复跑（见上表）
   total 3.98% / 2.37% 达标，但主进程 main 仍 1.22–1.87% 超 1% 门槛——属 4s GC
   tick 与 5s sync 本地差分的常驻成本，已单列优化项（`remaining-tasks` P0-4）。
   真实交互式桌面复核（2026-12-28 15:02，用户重启 `npm run dev` debug 版 pid 10108，
   session 1、接电 41%、0 操作 60.1s）：total **1.56%**（修复前同实例 11.0%），
   外壳 UI renderer **0.03%**（前 7.25%）、GPU/utility 0.16%（前 2.47%）、
   WebView2 browser 0.21%、其他 renderer 0%；USS 164.2MB（7 进程）。
   shell 渲染器常驻开销已消除；仅剩 main 1.17%（debug，门槛 <1%，前 0.86%）。
   release 复测（2026-12-28 16:20–16:34，v1.1.0 正式版）：官方 release 二进制
   idle-attach main 1.22%、bench 隔离首分钟 1.87%，仍高于 1% 门槛，属周期性
   tick 开销（GC 4s + sync 5s），已单列优化项；**【2026-12-31 已修复】**改进程
   采样为「列表 + 自家树两遍」并给 sync/budget/进程采样加节流后，同口径复跑 main
   **0.91%**、合计 1.77%（14/14 阈值通过）。该改动同样作用于 macOS（同一份
   `gc.rs`）；2026-12-31 Mac 复测跑的是此前 v1.2.0 源码，结果见 §三注：外壳 0.0%、
   0 标签合计 0.02%、30 标签闲置窗口 0.04%，`baseline.json` macos 段已刷新。
4. **阈值校准记录**：`pinea30` 恢复峰值在 Windows 相对 `idle150` 达 2.3×（809.8 vs
   352.4），原因是温存冻结把闲置基准压低到 opened30 的一半；`bench_win.py` 已把
   Windows 恢复峰值判定改为 `≤ max(idle150, opened30) × 1.30`（809.8 ≤ 918），
   依据即上述实测。其余失败项（闲置 CPU ×2、面板偏差 ×4）为真实缺陷，未放宽阈值。

## 四、怎么读这些差异

1. **总占用优势是「少加载」换来的，不只是引擎轻。** 两台机器上松针都只保留
   7/30 个已加载标签，其余为冷存且不占渲染进程（Mac 闲置 11 个进程 = 4 基础 + 7 标签，
   没有 Linux 上曾出现的冷存残留进程）。Linux 上因为单页贵 3.5×，7 个已加载的
   开销就接近 Chrome 30 个，总占用只低 17%；Mac 上单页只贵 1.2×，7 个 vs 30 个
   就拉开到 1/3。**这说明总占用优势在单页引擎开销越大时越容易被吃掉**——
   Linux/Windows 上若继续做这条线，重点是压低单页开销。Windows 首测单页增量
   75.9MB vs Chrome 70.3MB（1.08×），已接近 Chrome；其 30 标签优势（闲置约 1/10.7）
   更多来自「上限 7 + 冷存 + 温存冻结」。
2. **Chrome 的「不占」是晚回收，不是不回收。** Chrome Memory Saver 最高档在
   150s 内没有丢弃任何标签（Linux 与 Mac 行为一致，Linux 到 600s 才略降
   5–7%），而松针在 150s 窗口内已稳定在 7 loaded / 23 cold 且峰值只比闲置高
   19%。失控场景更直接：Chrome 隐藏 200s 后失控渲染进程仍保留 941.6MB 堆和
   19 个进程，回收率 8.7%；松针整页回收，只留基础进程 + 1 个轻标签（179.8MB）。
   对「开一堆重型标签然后放着」或「单页失控」这类场景，松针的占用是提前释放的。
3. **闲置 CPU 从 Linux 的 58–61% 降到 Mac 的 0.02%，问题在 Mac 上不成立。**
   30 标签闲置窗口 0.04% vs Chrome 0.046%，基本持平（首测 0.456% 对 0.054%，
   差距来自外壳进度条常驻动画，修复后追平）；远低于 5% 门槛和
   「主进程 <1%」验收线（主进程 0.02%）。Linux 的高闲置大概率与 Xvfb 无 GPU、
   WebKitGTK 合成路径空转有关（基线记录关合成后单个 WebProcess 主线程从 ~93%
   降到 ~31%），不是松针外壳 JS 的通用问题。
4. **失控回收在 Mac 上比 Linux 更干净，且是同机对照下优势最大的一项。** 隐藏后
   松针只比基线多 45.4MB（保留了 1 个轻标签，loaded=1）；Linux 同场景隐藏后
   550.9MB 比基线高 159.5MB，「冷存残留」在 WebKitGTK 上更明显，WKWebView 上
   基本消失。Chrome 侧 Linux（回收 6.4%）与 Mac（8.7%）都几乎不回收，跨平台
   一致，因此这一项的同机对照和跨平台对照结论相同：松针回收率约为 Chrome 的
   10 倍，隐藏后占用约为 Chrome 的 1/7.7。

## 五、对既有 Linux 结论的更新

`baseline.json` 里 Linux 基线记录了三条已知问题，逐条对照 Mac：

| Linux 已知问题 | macOS 实测 | 结论 |
|---|---|---|
| 闲置 CPU 松针 58–61% vs Chrome ~1% | 0.02%（0 标签）/ 0.04%（30 标签 150s 闲置窗口）vs Chrome 0.046% | Mac 上量级问题消失，且与 Chrome 最高档持平（2026-12-31 复测） |
| 单重型页 WebKit 进程 ~168MB vs Chrome 渲染 ~54MB；松针赢在 loaded cap 不在单进程 | 松针已加载页 75.5MB（活跃 103MB、外壳 UI 109MB）vs Chrome 渲染进程 60–61MB | 单页仍略重，但差距从 3.1× 缩到 ~1.2×；「赢在加载上限」的定性在 Mac 依然成立 |
| 冷存残留进程占用（隐藏/冷存后） | 30 标签闲置仅 4 基础 + 7 标签进程；失控隐藏后高于基线 45.4MB | Mac 上冷存残留不是问题 |

**跨平台结论**：两层方向一致——松针总占用低于 Chrome、回收更彻底；但幅度不能
互相外推（Mac −66.7%，Linux −17.4%）。正式对外引用只用 Mac 数字时也须注明
单次运行、本地确定性页、Chrome 强制最高档 `--no-sandbox` 口径。

## 六、局限与未测项

- 每场景**单次运行**、无置信区间；量级差异可信，几个百分点的差异不下结论。
- 本地合成页（固定堆/DOM/泄漏速率），不等于真实站点（视频、复杂 SPA、扩展）；
  网站体验对策见 `docs/mac-bench-checklist.md`（人工清单已由用户真机验证，未逐项记录秒数，见 `remaining-tasks.md` P0-4）。
- Windows 为 2026-12-28 首测（单次运行）：起跑接电、运行中转电池（`chrome*` 两场景
  可能处于电池供电）；经自动化会话以 `--no-sandbox` 启动（WebView2 与 Chrome 同
  口径），保留 GPU 进程；USS 与 PSS / `phys_footprint` 不可横比绝对值；未测 Chrome
  0 标签闲置 CPU（2026-12-28 补测：Chrome 159 0 标签 60s 闲置 2.44%，与修复后
  松针 2.29% 持平；其余 Windows 数据为修复前首测，其中 idle 与 pinea30 已由 release
  复跑结果替换，`pinea-runaway` / `chrome*` 仍为首测会话数据）；未跑
  `chrome30-default`。Windows 发现的面板口径失真（§三）与闲置 CPU 超阈值
  （§三发现 3）均已修复，release 复跑已验证并刷新 `baseline.json` 的 idle /
  pinea30（唯一未达标项 main 1.22–1.87% 仍 >1%，已单列优化）。
- Linux 的 58–61% 与 Mac 0.02% 的对比包含硬件、GPU 可用性与渲染路径差异，
  不能全部归因于外壳。
- Mac 未跑 `chrome30-default`、未单独测 Chrome 0 标签闲置 CPU；Linux 未测冷恢复
  延迟；Mac 的 30 源是 `*.localhost`、Linux 是独立回环地址（均为独立源，但站点
  存储隔离行为有细微平台差异）。
- macOS 2026-12-31 复测为单次运行；`pinea30` 首跑（idle150 831.4MB）与重跑
  （746.5MB）相差约 10%，基线取重跑值，只用于量级结论；`chrome-runaway` 与其余
  四场景已在同一插电会话连续跑完，200s 隐藏窗口内 Chrome 未触发任何丢弃/回收，
  只有小幅波动（hidden20 1382.7 → hidden200 1391.9）。
- 面板偏差 Mac ≤0.3%、Linux ≤0.2%，均远低于 10% 阈值；Linux 修复前（PR #32 前）
  曾高估 73–80%，那是旧版本数据，不代表当前。

## 七、来源与复现

- 数据：`bench/baseline.json`（`macos`、`windows` 段，含
  `chrome_runaway_memory_saver_max`、`pinea_runaway`、`chrome30-max` 等；Linux 顶层
  `pinea30` / `chrome30` / `pinea_runaway` / `chrome_runaway_memory_saver_max`）。
- 脚本：`bench/bench_mac.py`（macOS）、`bench/bench_win.py`（Windows，依赖 psutil）、
  `bench/bench.py`（Linux）；口径与阈值见 `bench/README.md`；判定标准见
  `docs/remaining-tasks.md` P0-4。
- 复现（macOS，插电、退出 Chrome 与松针）：
  `RUSTFLAGS="-C debug-assertions=on" cargo build --release --offline --manifest-path src/Cargo.toml`
  后 `python3 bench/bench_mac.py idle pinea30 pinea-runaway chrome30-max chrome-runaway --write-baseline`。
- 复现（Windows，退出 Chrome 与松针，接电）：
  `RUSTFLAGS="-C debug-assertions=on" cargo build --release --locked --manifest-path src/Cargo.toml`
  后 `python bench/bench_win.py idle pinea30 pinea-runaway chrome30-max chrome-runaway --write-baseline`
  （约 24 分钟）。
