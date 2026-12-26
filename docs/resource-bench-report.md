# 资源占用对标报告：松针 vs Chrome（macOS 真机 + Linux 基线对比）

日期：2026-12-26｜数据来源：`bench/baseline.json`（`macos` 段 + Linux 顶层键）、
`bench/out-mac/results.json` 与 `console*.log`（本地原始产物，未入库）｜复现：
`bench/README.md`。

## 一、结论

**从资源占用看，macOS 真机上松针相对 Chrome 有明确优势，但优势来自「加载上限 + 冷存」
机制，而不是单标签引擎开销；闲置 CPU 不占优，只是绝对量已可忽略。**

- **多标签总占用：约 1/3。** 30 个重型标签（32MB 堆 + 3000 DOM）闲置 150s 后，
  松针 **747.7MB**（仅 7 个已加载，23 个冷存）vs Chrome Memory Saver 最高档
  **2243.3MB**（30 个全载），省 **66.7%**（物理口径 `phys_footprint`）。
  0 标签基线 125.3MB vs Chrome 252.2MB。
- **单标签成本不占优，但 Mac 上差距很小。** 松针每个已加载重型标签约
  **75–80MB**（活跃页约 103MB），Chrome 渲染进程约 **60–67MB**（含共享进程后
  均摊 66.4MB/标签），约 **1.2×**。Linux 上这个比值曾是 **3.5×**
  （165.6MB vs 47.8MB）——WKWebView 的单页开销比 WebKitGTK 接近 Chrome 得多。
- **闲置 CPU：绝对值极低，相对值高于 Chrome。** Mac 上松针 0 标签 60s 稳态
  **0.40%** 单核（主进程 0.12% / 外壳 UI 渲染 0.17% / 其他 helper 0.11%）；
  30 标签场景的 150s 闲置窗口 **0.46%** vs Chrome 同窗口 **0.054%**（约 8.4×，
  差值 0.4 个百分点/核）。两者都远低于 5% 门槛；Linux 上的 58–61% 高闲置
  在 Mac/WKWebView 上没有复现。
- **失控标签回收：明显优于 Chrome。** 失控页（25MB/s 泄漏 + rAF/定时器忙等）
  前台 70s 切成隐藏 200s 后，Mac 同机对照：松针 1423.4MB → **169.5MB**
  （回收 **88.1%**，loaded=1，仅比基线高 43MB）；Chrome 最高档 1495.7MB →
  **1374.8MB（回收仅 8.1%）**，隐藏后失控页渲染进程仍占 941.6MB、19 个进程
  一个没少。隐藏后松针占用约为 Chrome 的 **1/8**；Linux 上 Chrome 同场景回收
  6.4%，两平台的 Chrome 行为一致（几乎不释放）。
- **松针相对 Chrome 的内存优势，Mac（−66.7%）比 Linux（−17.4%）大得多**，
  不能跨平台套用比例；Windows WebView2 未测。

## 二、测试条件与口径

| 项目 | Linux 基线（2026-12-25） | macOS 真机（2026-12-26） |
|---|---|---|
| 机器 | dev1，Debian 13，4 vCPU / 8GB，Xvfb 1440x900，**无 GPU（软件渲染）** | MacBook Air M1（MacBookAir10,1），8 核 / 16GB，**插电**，真 GPU |
| 引擎 | WebKitGTK 2.54.5 / Chrome 158.0.8127.107 | WKWebView（macOS 27.0.1）/ Chrome 159.0.8154.113 |
| 内存口径 | 进程树 **PSS**（`smaps_rollup`） | 进程树 **`phys_footprint`**（`proc_pid_rusage`，活动监视器「内存」同口径） |
| CPU 口径 | 进程树 ticks 差分（100% = 1 核） | user+system ns 差分（100% = 1 核） |
| 归属方式 | 进程树 | WKWebView XPC helper 按启动前基线差分；Chrome 按 `.app` 路径 |
| 页集 | 本地确定性页：重型 32MB 堆 + 3000 DOM；失控 25MB/s 至 900MB + rAF/定时器；30 个独立源 | 同页集；30 源用 `h1..h30.localhost`（macOS 不路由 127.0.0.0/8） |
| 松针策略 | `loaded_cap=7`、`warm_min=1`、`cold_min=2` | 同左（默认） |
| Chrome 对照 | Memory Saver 最高档：`state=2, aggressiveness=2, time_before_discard=2min`（写入 Local State 并校验保留） | 同左，且统一带 `--no-sandbox`（与 Linux 同口径） |
| 运行 | `bench/bench.py`，单次 | `bench/bench_mac.py`，单次；含 `chrome-runaway` 补测，14 项阈值全过 |
| 补测记录 | — | `chrome-runaway` 于 13:02 插电单独补跑（4 分 43 秒）；其余四场景在 11:39–12:04 同一插电会话 |

**口径警示**：PSS 与 `phys_footprint` 记账方式不同（共享页/压缩页/文件页处理
不一样），**绝对 MB 不能跨平台横比**，只比「同平台内松针与 Chrome 的比值」和
方向性结论。硬件与渲染条件也不同（Linux 无 GPU，Mac 真 GPU），这也是 CPU 差异
的重要背景。

## 三、核心数据对比

内存单位 MB；Linux 为 PSS，macOS 为 `phys_footprint`。

| 指标 | Linux 松针 | Linux Chrome 最高档 | macOS 松针 | macOS Chrome 最高档 |
|---|---|---|---|---|
| 0 标签基线 | 392.7 | 442.7 | 125.3 | 252.2 |
| 30 重型标签已加载数 | 7 / 30 | 30 / 30 | 7 / 30 | 30 / 30 |
| 30 标签打开后 | 1552.8 | 1887.4 | 754.1 | 2270.0 |
| 闲置 150s | **1551.7** | **1877.7** | **747.7** | **2243.3** |
| 松针相对 Chrome（闲置） | **−17.4%** | — | **−66.7%** | — |
| 单标签增量成本（松针 vs Chrome） | 165.6 vs 47.8（3.5×） | — | 79.2 vs 66.4（1.2×） | — |
| 恢复后 | 1629.1 | 2029.6 | 759.0 | 2415.0 |
| 恢复期峰值（相对闲置） | 1639.6（+5.7%） | — | 890.2（+19.0%） | — |
| 面板 `total_mb` vs 外部口径偏差 | ≤0.2%（P0 修复后） | — | ≤0.5% | — |
| 进程数（闲置） | 未分项单列 | — | 11（4 基础 + 7 已加载） | 38 |
| 闲置 CPU（30 标签场景 150s 窗口） | 见下注 | 见下注 | 0.456% | 0.054% |
| 冷恢复 p50 | 未测（脚本无此计时） | — | 0.19s（n=23） | 无（150s 内未丢弃任何标签） |
| 失控页前台 70s | 1758.6 | 1599.6 | 1423.4 | 1495.7 |
| 失控页隐藏 200s | **550.9**（回收 68.7%，高于基线 159.5） | **1496.8**（回收 6.4%） | **169.5**（回收 88.1%，高于基线 43.1） | **1374.8**（回收 8.1%，19 进程不变） |

注：
- 回收率 = 1 − 隐藏后/前台（与 `bench/baseline.json` 一致）；扣基线后松针
  Linux 为 88.3%、Mac 为 96.7%。
- Linux 闲置 CPU：基线记录松针 58–61% 单核、Chrome ~1%（`known_issues_at_baseline`），
  `remaining-tasks.md` 另记「修复后约 32%」（未在 `baseline.json` 单列分项）；
  Mac 0 标签 60s 稳态 0.40%，打开阶段 0.90% vs Chrome 0.51%。
- Linux Chrome 在 150s 内存 Memory Saver 最高档几乎没动作（闲置 1877.7 甚至略高于
  Chrome 默认档 1851.1）；600s 采样区间 1774.4–1825.0 仅小幅回落。Mac 上 150s
  窗口内同样 30 个标签一个都没丢弃（`tabs_after_idle=31`，恢复 n=0/30）。
- 恢复峰值：Mac 峰值 890.2 来自 tick 采样（连续激活冷标签期间），阈值 ≤ 闲置 ×1.30。

## 四、怎么读这些差异

1. **总占用优势是「少加载」换来的，不只是引擎轻。** 两台机器上松针都只保留
   7/30 个已加载标签，其余为冷存且不占渲染进程（Mac 闲置 11 个进程 = 4 基础 + 7 标签，
   没有 Linux 上曾出现的冷存残留进程）。Linux 上因为单页贵 3.5×，7 个已加载的
   开销就接近 Chrome 30 个，总占用只低 17%；Mac 上单页只贵 1.2×，7 个 vs 30 个
   就拉开到 1/3。**这说明总占用优势在单页引擎开销越大时越容易被吃掉**——
   Linux/Windows 上若继续做这条线，重点是压低单页开销（本次未验证 Windows）。
2. **Chrome 的「不占」是晚回收，不是不回收。** Chrome Memory Saver 最高档在
   150s 内没有丢弃任何标签（Linux 与 Mac 行为一致，Linux 到 600s 才略降
   5–7%），而松针在 150s 窗口内已稳定在 7 loaded / 23 cold 且峰值只比闲置高
   19%。失控场景更直接：Chrome 隐藏 200s 后失控渲染进程仍保留 941.6MB 堆和
   19 个进程，回收率 8.1%；松针整页回收，只留基础进程 + 1 个轻标签（169.5MB）。
   对「开一堆重型标签然后放着」或「单页失控」这类场景，松针的占用是提前释放的。
3. **闲置 CPU 从 Linux 的 58–61% 降到 Mac 的 0.40%，问题在 Mac 上不成立，
   但相对 Chrome 仍高。** 绝对差只有 0.4 个百分点/核，远低于 5% 门槛和
   「主进程 <1%」验收线（主进程 0.12%）。Linux 的高闲置大概率与 Xvfb 无 GPU、
   WebKitGTK 合成路径空转有关（基线记录关合成后单个 WebProcess 主线程从 ~93%
   降到 ~31%），不是松针外壳 JS 的通用问题。
4. **失控回收在 Mac 上比 Linux 更干净，且是同机对照下优势最大的一项。** 隐藏后
   松针只比基线多 43MB（保留了 1 个轻标签，loaded=1）；Linux 同场景隐藏后
   550.9MB 比基线高 159.5MB，「冷存残留」在 WebKitGTK 上更明显，WKWebView 上
   基本消失。Chrome 侧 Linux（回收 6.4%）与 Mac（8.1%）都几乎不回收，跨平台
   一致，因此这一项的同机对照和跨平台对照结论相同：松针回收率约为 Chrome 的
   10 倍，隐藏后占用约为 Chrome 的 1/8。

## 五、对既有 Linux 结论的更新

`baseline.json` 里 Linux 基线记录了三条已知问题，逐条对照 Mac：

| Linux 已知问题 | macOS 实测 | 结论 |
|---|---|---|
| 闲置 CPU 松针 58–61% vs Chrome ~1% | 0.40%（0 标签）/ 0.46%（7 标签闲置窗口）vs Chrome 0.054% | Mac 上量级问题消失；相对仍高 8.4×，绝对值可忽略 |
| 单重型页 WebKit 进程 ~168MB vs Chrome 渲染 ~54MB；松针赢在 loaded cap 不在单进程 | 松针已加载页 75–80MB（活跃 103MB）vs Chrome ~60–67MB | 单页仍略重，但差距从 3.1× 缩到 ~1.2×；「赢在加载上限」的定性在 Mac 依然成立 |
| 冷存残留进程占用（隐藏/冷存后） | 30 标签闲置仅 4 基础 + 7 标签进程；失控隐藏后高于基线 43MB | Mac 上冷存残留不是问题 |

**跨平台结论**：两层方向一致——松针总占用低于 Chrome、回收更彻底；但幅度不能
互相外推（Mac −66.7%，Linux −17.4%）。正式对外引用只用 Mac 数字时也须注明
单次运行、本地确定性页、Chrome 强制最高档 `--no-sandbox` 口径。

## 六、局限与未测项

- 每场景**单次运行**、无置信区间；量级差异可信，几个百分点的差异不下结论。
- 本地合成页（固定堆/DOM/泄漏速率），不等于真实站点（视频、复杂 SPA、扩展）；
  网站体验对策见 `docs/mac-bench-checklist.md`（人工清单仍未完成）。
- **Windows / WebView2 未测**；Linux 的 58–61% 与 Mac 0.40% 的对比包含硬件、
  GPU 可用性与渲染路径差异，不能全部归因于外壳。
- Mac 未跑 `chrome30-default`、未单独测 Chrome 0 标签闲置 CPU；Linux 未测冷恢复
  延迟；Mac 的 30 源是 `*.localhost`、Linux 是独立回环地址（均为独立源，但站点
  存储隔离行为有细微平台差异）。
- `chrome-runaway` 为 13:02 单独补跑（插电、同机、同脚本参数），与前四场景不在
  同一会话；该场景 200s 隐藏窗口内 Chrome 未触发任何丢弃/回收，只有小幅波动
  （hidden20 1379.7 → hidden200 1374.8），结论不受会话差异影响。
- 面板偏差 Mac ≤0.5%、Linux ≤0.2%，均远低于 10% 阈值；Linux 修复前（PR #32 前）
  曾高估 73–80%，那是旧版本数据，不代表当前。

## 七、来源与复现

- 数据：`bench/baseline.json`（`macos` 段，含 `chrome_runaway_memory_saver_max`、
  `pinea_runaway`、`chrome30-max` 等；Linux 顶层 `pinea30` / `chrome30` /
  `pinea_runaway` / `chrome_runaway_memory_saver_max`）。
- 脚本：`bench/bench_mac.py`（macOS）、`bench/bench.py`（Linux）；口径与阈值见
  `bench/README.md`；判定标准见 `docs/remaining-tasks.md` P0-4。
- 复现（macOS，插电、退出 Chrome 与松针）：
  `RUSTFLAGS="-C debug-assertions=on" cargo build --release --offline --manifest-path src/Cargo.toml`
  后 `python3 bench/bench_mac.py idle pinea30 pinea-runaway chrome30-max --write-baseline`。
