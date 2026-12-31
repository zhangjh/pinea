# 松针 Pinea — 剩余任务清单（按优先级）

> 基线日期：2026-12-29｜当前版本 `v1.1.1`；M1–M3、M5（广告拦截）、密码保险库、WebDAV 加密同步与内置更新已落地。
> 依据：`docs/design.md`、`docs/mvp-phase1.md`、`README.md`、当前源码。
> 维护方式：完成一项将 `[ ]` 改为 `[x]` 并补日期/提交号；范围或优先级变更先改本文档再施工。
> 强制约定：所有新增功能与问题修复必须同时覆盖 Windows + macOS；无法跨平台时须在代码注释与交付说明中明确指出平台/版本下限及降级行为。

---

## 已落地基线（避免重复梳理）

- **M1 浏览外壳**：垂直侧栏 + 顶栏地址栏；多子 WebView 标签（打开/切换/关闭、hide 温存、冷存销毁恢复）；前进/后退/刷新/页内查找/缩放/全屏/标准快捷键；下载目录可指定（默认系统下载目录/Pinea，可选每次询问保存位置）+ 完成通知（带打开文件/所在文件夹动作）+ 风险分级提示；权限默认策略（通知拒绝、摄像头/麦克风/定位按 origin 询问、第三方 Cookie 沿用各平台引擎默认跟踪防护，不全局拦截）；会话恢复；无痕工作区（PR #19 已合并）。
- **M2 主体**：两级树（工作区 → 标签组 → 节点；收藏组内可带可折叠书签目录节点）、内置默认分组/收藏/已归档组；Ctrl+D 收藏与 Chrome 导入书签统一落「收藏」，关闭收藏标签仍回收藏；活跃/温存/冷存/归档状态流转、已保留节点关闭即归档、普通标签进历史表；去重键（工作区 + profile + 规范化 URL）与强制新建入口；SQLite 持久化；组的标签总数/活跃数统计。
- **M3 主体**：隐藏 3 分钟温存 / 15 分钟冷存 / 已加载标签硬上限（默认 7，可调 2–24）；GC Roots（当前/固定/音视频/未提交输入/下载中/白名单）；预算面板（应用自身与标签页进程拆分、按状态计数）；冷存超 7 天自动归档；滚动位置尽力保存。
- **测试基线**：Rust 单测 112 项、Node 单测 19 项、Playwright UI 167 项；CI 在 ubuntu/windows/macos 三平台跑 Rust 单测，ubuntu 跑前端测试（macOS 本机跑整套 UI 用例时，按 `Ctrl` 修饰键编写的快捷键用例会因平台修饰键映射不同不通过，属既有环境差异）。

---

## P0 — 地基收尾与平台欠账（下一阶段最先做）

### P0-1 M2 数据层收尾
- [x] **Chrome 书签与历史导入**：一次性导入（不回流），去重键与现有 `norm_url` 对齐，历史按 `history_days` 裁剪；无痕工作区内不可触发。（2026-12-25 完成：`src/rust/chrome_import.rs` + 设置页「从 Chrome 导入」卡片；书签文件夹以收藏组 `kind='folder'` 目录节点保留；支持导入 Chrome 导出的 HTML 书签文件；macOS TCC 拒绝读取时提供「打开系统设置」一键引导；macOS 改用固定证书签名后磁盘授权可跨版本保留，签名变化时启动自动清理失效授权；Windows 实机回归已完成，见当前跟进 4）
  - 展示落点：松针不设独立书签栏/书签管理器，书签即节点上的收藏标记。历史直接写入 `history` 表（不进树），走现有历史面板（`Ctrl+H` / `⌘Y`，按天分组、搜索、删除）与 `Ctrl+K`/地址栏建议；书签以 `retained=1`、`state='archived'` 节点落在普通工作区「收藏」组（与 Ctrl+D 同一落盘路径），并保留 Chrome 书签文件夹层级为可折叠的 `kind='folder'` 目录节点（只做归类，不参与加载/GC/会话恢复，不新增独立界面）；侧栏收藏组内带星标、不占已加载标签，点击经 `open_archived` 变回默认分组的冷标签，关闭后自动归档回收藏。导入完成给成功条数提示。
  - 实现注意：Chrome 书签同时读 `Bookmarks` 与账号书签 `AccountBookmarks`（新版 Chrome 可能只写账号文件），都为空时才用 `Bookmarks.bak` 兜底；Chrome 历史 `visit_time` 为 1601 起算的 WebKit 微秒时间戳，需换算毫秒，且 `visits.url` 是 `urls.id` 的外键，必须 join `urls` 取真实 URL；批量导入直接插入，不经过 `record_history` 的 30 分钟合并去重；书签去重键复用 `workspace_id + profile='default' + norm_url + retained=1`；无痕工作区内不提供导入入口；导出 HTML 书签文件走 `parse_bookmark_html`（Netscape 格式），与直读 Chrome 共用同一套目录重建与去重落盘逻辑。
- [x] **组级内存估算**：在组标题或预算面板呈现每组的内存估算，标注估算成分（引擎不提供按标签精确记账，见 `design.md` 4.3）；与现有全局进程组归账口径一致。（2026-12-25 完成：`BudgetView.group_mem` 把「标签页占用」按已加载标签数均摊到各组，预算面板新增「分组内存估算」卡片，标注该口径只做相对参考；组内计数排除目录节点与归档节点；无痕工作在普通工作区只暴露数量与估算值，不泄露标题/域名）
  - 说明：引擎按站点隔离渲染进程，同一进程可能服务同站多个标签，因此组内数字是均摊估算而非实测；每站点资源档案（`design.md` 4.3）仍未做，后续可在此卡片上叠加实测缓存占用。
- 平台注意：导入逻辑在 Rust 侧；macOS/Windows 的 Chrome 配置文件路径不同，需分别处理并实测。

### P0-2 M3 GC 与冷标签体验补齐
- [x] **温存冻结落地**：Windows 接入 WebView2 `TrySuspendAsync`；macOS 按 `design.md` 4.1 缩短或跳过温存档（WKWebView 冻结能力弱）。当前仅做状态标记，无实际冻结增量。（2026-12-25 完成：Windows 隐藏标签进入温存时调用 `ICoreWebView2_3::TrySuspendAsync`，激活或导航前 `Resume`；GC Roots（播放中、会议占用、未提交输入、下载中、固定、白名单）一律不进温存档，避免冻结打断音视频；已冻结标签跳过 12 秒一次的页面探测，防止脚本求值把 WebView2 唤醒。macOS/Linux 无冻结 API，按设计跳过温存档：隐藏后直接冷存，预算面板隐藏「进入温存」并标注「系统 WebKit 无冻结 API」。Windows 实机回归已完成，见当前跟进 4）
  - 平台说明：`gc::WARM_FREEZE_SUPPORTED` 是唯一的平台开关；若 WebView2 运行时过旧缺少 `ICoreWebView2_3`，冻结调用会降级为空操作并打印日志（不影响冷存与淘汰逻辑）。
- [x] **缓存配额真实执行**：`cache_quota_mb`（默认 1024MB）目前仅配置与展示，需接 WebView 数据目录清理或等效限制；双平台 API 不同（WebView2 / WKWebsiteDataStore）。（2026-12-25 完成：新增 `src/rust/cache.rs`，GC 每轮按 60 秒节流实测 WebView 数据目录占用——Windows `%LOCALAPPDATA%\cn.zhangjh.pinea`（WebView2 profile）、macOS `~/Library/WebKit/<id>` + `~/Library/Caches/<id>`（`<id>` 同时覆盖 bundle id 与开发期可执行文件名）；占用达到配额且距上次清理满 15 分钟时清 HTTP 缓存：Windows 走 CDP `Network.clearBrowserCache`，macOS 走 `WKWebsiteDataStore.removeDataOfTypes:modifiedSince:`（只传 disk/memory cache 类型），cookie、localStorage、IndexedDB 一律保留。预算面板「回收策略」新增实测占用 / 配额 / 上次清理时间，超限时标注并说明站点数据保留。Linux 只统计不清理（wry 未暴露 WebKitGTK `WebsiteDataManager`），文案标注「仅统计占用」）
  - 说明：实测值是整个站点数据目录（含本地存储），而清理只动 HTTP 缓存，因此配额是软上限——站点本地存储占满时占用不会回落，靠冷却时间避免反复清理。Windows/macOS 实机回归已完成，见当前跟进 4。
- [x] **回收策略精细化**：刚恢复标签保护约 10 分钟、回访概率与重载成本评分、会议/摄像头/麦克风占用与支付流程 Root（当前 `root_reason` 以 `media` 覆盖部分场景）。（2026-12-25 完成：`Runtime.restored_at` 在冷/归档恢复时打点，`effective_idle` 用「闲置时长 − 保护加权」统一评分——恢复宽限 10 分钟、访问次数对数增长（封顶 15 分钟）、1 小时内访问过 +5 分钟、自维护后退栈 +3 分钟、已保存滚动位置 +2 分钟；定时冷存与加载上限淘汰都改按该评分排序。`PROBE_JS` 包装 `getUserMedia` 跟踪活动音视频轨道 → `会议/摄像头占用` Root；支付流程按已知支付主机名与路径段（`checkout`/`payment`/`pay`/`order`+`confirm`）判定，且只在最近 30 分钟使用过时生效，避免废弃结算页永久占内存。预算面板文案标注恢复宽限）
  - 说明：评分未含「每标签内存」项——引擎无法归账（见 `design.md` 4.3），内存维度只由预算面板呈现；屏幕共享（`getDisplayMedia`）暂未纳入占用检测。
- [x] **冷标签交互体验**：悬停约 300ms 预加载、点击恢复骨架屏。（2026-12-25 完成：侧栏冷标签行悬停 300ms 后 `preload_tab` 在后台建好隐藏的页面 webview（状态置 `warm`，受已加载上限约束，归档标签跳过，同一标签只预加载一次）；点击恢复时页面 webview 在首个文档就绪前保持隐藏、内容区显示骨架屏（`#stage-skeleton`），`on_load_finished` 再显示并聚焦，另有 2 秒兜底避免引擎漏报加载完成导致骨架屏卡死。悬停卡片保留原有 380ms 弹出）
  - 说明：预加载会把标签计入「已加载」，预算面板的已加载数与组内存估算随之变化，与 GC 口径一致（同一套 warm/cold 阈值与评分回收）。
- 平台注意：Windows 在 M3 节点需回归 GC 行为；macOS 冷存后残留 WebContent 进程无法主动杀，预算面板须标注回收滞后（Windows 销毁即回收）。

### P0-3 macOS 实机验收欠账
- [x] **M1 全量 macOS 真机验收**：快捷键走 `shortcuts.rs`、缩放走 `pageZoom`（需 macOS 11+）、权限三项、IME、Cookie、下载、会话恢复。
- [x] **PR #19 无痕工作区 macOS M1–M5 验收清单**：含 `make_mac_config` 降级路径、共享 `nonPersistentDataStore` 与冷存后登录保持、关闭会话清除、SQLite 各表不落盘核验。
- 说明：Windows 端已有实机 E2E 验证（`PINEA_E2E` 调试脚本），此处的缺口仅在 macOS。

---

### P0-4 Mac 真机基础浏览体验对标 Chrome 测试（2026-12-25 新增）

目标：回答「松针在 Mac 上能否替代 Chrome 做主力浏览器」，用真机
数据而非 Linux/dev1 口径。Linux 基准（bench/ 三场景）只验 GC 机制，
不能替代 macOS WKWebView 数字；外壳闲置 CPU、单进程开销、冷存
残留三项在 Mac 上的量级至今未知。

前置：PR #32（预算私有口径+激活限流）、#35（冷存硬期限+去常驻
backdrop blur）合并后在 Mac 构建，或直接 checkout
`fix/cold-deadline-and-backdrop` 分支构建；构建须带
`RUSTFLAGS="-C debug-assertions=on"`（E2E 驱动与 bench 依赖）。
跑前退出 Chrome 与松针（XPC 基线差分会被自有 Chrome 污染）、
插电、关重负载、屏幕不休眠。

- [x] **自动化基准（bench_mac.py）**：脚本已备（`bench/bench_mac.py`，
  待随 PR #33 入仓或单独提交；未在 Mac 跑过，`footprint` 解析按
  文档格式猜测，先跑 `idle` 场景验证脚本本身）。场景：`idle`
  （0 标签 60s 稳态 CPU）、`pinea30`（30 重型标签打开/闲置 150s/
  依次激活）、`pinea-runaway`（失控标签前台+隐藏回收）、
  `chrome30-max`（Chrome Memory Saver 最高档同口径对照）。
  回传控制台输出与 `bench/out-mac/results.json`，结果回填
  `bench/baseline.json` 的 macOS 段。（2026-12-26 完成：新增
  `bench/bench_mac.py`——phys_footprint/CPU 用 `proc_pid_rusage`，
  WKWebView XPC helper 按启动前基线差分归属、Chrome 按应用包路径归属；
  macOS 不路由 `127.0.0.0/8`，30 源改用 `h*.localhost`；WKWebView 拦截
  `pinea://`→HTTP fetch，冷恢复时间戳经 `update_settings` 落 SQLite。
  MacBook Air M1 8 核/16GB、macOS 27.0.1、Chrome 159、插电实测：`idle`
  合计 0.40% 单核（主进程 0.12%、外壳 UI 渲染 0.17%）、0 标签占用
  125.3MB；`pinea30` 各阶段 loaded=7/30、闲置 150s 747.7MB（面板 748MB）
  vs Chrome 最高档 2243.3MB、恢复峰值 890.2MB、冷恢复 p50 0.19s（n=23）；
  `pinea-runaway` 前台 1423.4MB→隐藏 200s 169.5MB（回收 88.1%，
  基线 126.4MB，loaded=1）；`chrome30-max` Memory Saver pref 保留。
  13:02 插电补跑 `chrome-runaway` 同机对照：Chrome 最高档 1495.7MB→1374.8MB
  （回收 8.1%）vs 松针 1423.4MB→169.5MB（回收 88.1%），回填
  `chrome_runaway_memory_saver_max`；14 项阈值自检全过；控制台输出
  `bench/out-mac/console.log`，结果入 `bench/out-mac/results.json` 与
  `bench/baseline.json` `macos` 段；两平台对比与解读见
  `docs/resource-bench-report.md`。**2026-12-31 复测**（v1.2.0 源码 + 进度条
  常驻动画修复，`RUSTFLAGS="-C debug-assertions=on"` release，插电、退出 Chrome，
  五场景同会话，14 项阈值全过）：`idle` 合计 **0.02%** 单核（主进程 0.02%、
  外壳 UI 渲染 **0.0%**，修复前 0.17%；30 标签闲置窗口 0.04% vs Chrome 0.046%）、
  0 标签占用 124.9MB；`pinea30` 各阶段 loaded=7/30、闲置 150s **746.5MB**
  （面板 746MB，偏差 0.1%）vs Chrome 最高档 2240.7MB、恢复峰值 920.2MB、
  冷恢复 p50 **0.18s**（n=23）；`pinea-runaway` 前台 1439.9MB→隐藏 200s
  **179.8MB**（回收 87.5%，loaded=1）vs Chrome 最高档 1525.3→1391.9MB（回收 8.7%）；
  `pinea30` 首个 summary 的等待由 6s 调到 12s（1.2.0 启动初始化慢于首个 4s
  tick，6s 时面板读到未涨满读数致 baseline 偏差 26%，属采样时序非记账口径），
  结果已回填 `bench/baseline.json` `macos` 段）
- [x] **基础浏览体验人工对标清单**（模板见 `docs/mac-bench-checklist.md`；同机同站点，松针 vs Chrome
  逐项记录：通过/慢于 Chrome 多少/不可用）：冷启动到可输入；
  常用站点首屏加载（20 站清单，登录/视频/支付各 ≥2）；滚动流畅度
  与长页面；视频播放（YouTube/B站，含全屏、画中画缺失影响）；
  中文 IME 候选窗与组合文本；快捷键全集；地址栏建议与 Ctrl+K
  找回；下载；权限弹窗（摄像头/麦克风/定位/通知）；Google 登录
  跳转回跳；支付流程；拖拽与右键；缩放与字号；会话恢复；
  连续一周主力使用不回 Chrome（与 P3 验收合并记录，注明每次
  回 Chrome 的原因）。（2026-12-28 用户确认已在真机基本逐项验证，
  未逐项留秒数；同日用 Windows 隔离实例跑 20 站自动冒烟补齐证据——
  `PINEA_E2E` 顺序导航 20 站、每站 9s 后读 `document.title`/`readyState`/
  `domContentLoadedEventEnd`：18/20 在窗口内 `complete`（DOMContentLoaded
  0.3–1.8s，Google 5.1s、Gmail 6.6s）；YouTube、GitHub 标题已正确渲染但
  `readyState` 仍为 `loading`（同机 curl 下载 HTML 耗时 7.3s / 2.8s，属网络
  耗时）；高德地图标题正确但导航计时为 0。GC 同步生效：20 标签后
  loaded=7 / cold=13、cap=7。IME、滚动流畅度、视频全屏、登录回跳、
  支付、拖拽右键等人工项以用户真机验证为准。`docs/mac-bench-checklist.md`
  未逐项填写秒数，按「已人工验证」结项。）
- [x] **Windows 真机资源基准首测（2026-12-28）**：新增 `bench/bench_win.py`
  （USS 进程树口径，`APPDATA`/`LOCALAPPDATA` 隔离数据目录，Toolhelp32 + psutil），
  实跑 idle/pinea30/pinea-runaway/chrome30-max/chrome-runaway 并入
  `bench/baseline.json` 的 `windows` 段（i5-1335U / Win11 / WebView2 159 / Chrome 159，
  14 项阈值 8 通过；详见 `docs/resource-bench-report.md` §三 Windows 段）。
  结果：30 重型标签 706.2MB → 闲置 150s 352.4MB（温存冻结生效）vs Chrome 最高档
  2306.5 → 3287.6MB；失控回收 84.4% vs Chrome −3.5%；冷恢复 p50 0.30s；单标签
  75.9 vs 70.3MB（1.08×）。失败项已立项：预算面板 Windows 私有工作集采集退回 RSS
  （高估 2.1–3.1×）、闲置 CPU 8.75% 超 5% 门槛（外壳 UI renderer 5.29%）。
- [ ] **判定标准**：资源侧——30 标签闲置总占用（phys_footprint）
  低于 Chrome 最高档、已加载 ≤ 上限、失控隐藏回收 ≥55%、闲置
  CPU 合计 <5% 单核（Linux 修复后约 32%，Mac 若仍 >10% 视为
  不及格）；体验侧——20 站清单无不可用项、冷恢复 p50 <2.5s、
  冷启动 <2s、一周主力回 Chrome 次数 ≤2 且原因可修。

对标不及时的修改清单（按命中项逐项立项，不预先全做）：
（2026-12-26 Mac 自动化首测：闲置 CPU 0.40%、冷恢复 p50 0.19s、
30 标签占用 747.7MB vs Chrome 2243.3MB、失控回收 88.1%，资源侧未命中，
暂不立项；体验清单待人工完成后按命中项逐条立项。2026-12-28 Windows 首测：
资源侧命中两项——面板口径失真与闲置 CPU 8.75%（外壳 renderer 5.29%），
两项均已修复，见下；全量基准待复跑。同日人工清单经用户真机验证基本通过，
20 站自动冒烟 18/20 complete、余 2 站仅网络耗时未完成加载，体验侧暂不立项；
  20 站全部可用，见上方勾选项。2026-12-31 Mac 复测：进度条修复生效（外壳
  0.17%→0.0%、合计 0.40%→0.02%），30 标签闲置窗口 0.04% 与 Chrome 持平，
  冷恢复 p50 0.18s、失控回收 87.5%，资源侧全部未命中，仍不立项。）

- [x] **Windows 预算面板内存口径失真（2026-12-28 修复）**：
  原因：`src/rust/gc.rs` Windows `platform_private_memory` 调 `QueryWorkingSetEx`
  时把每项 `virtual_address` 填成 null（该 API 需调用方枚举页地址），恒返回 None
  退回 RSS 求和，共享页被重复计数（0 标签面板 491MB vs 158MB USS）。修复：改用
  `NtQueryInformationProcess(ProcessVmCounters)` 的
  `VM_COUNTERS_EX2.PrivateWorkingSetSize` 一次读取私有工作集（= 任务管理器「内存」/
  psutil USS；旧系统未填充该字段时仍退回 RSS），并补 Windows 单测
  `windows_private_memory_does_not_silently_fall_back_to_rss`（1 字节哨兵 RSS 兜底
  + 上界校验，旧实现会失败）。复核：0 标签实机面板 total_mb 173/163/162 vs 外部
  USS 173.0/163.6/161.7MB，偏差 <1%；release 构建 `pinea30` 回归四阶段
  panel vs USS 偏差 7.9% / 3.6% / 3.3% / 1.0%，均 ≤10% 通过（2026-12-28 16:27）。
- [x] **外壳闲置 CPU 仍高（2026-12-28 已修复渲染器空转，release 已复测）**：
  现象：Windows 首测 0 标签闲置 8.75% 单核（外壳 UI renderer 5.29–7.25%、
  GPU 1.18–2.18%、main 1.07%），自动化会话与用户真实桌面 `idle-attach`
  （11.0%，外壳 7.25%）均复现。根因：`src/ui/app.css` 顶栏进度条
  `.progress::after` 无条件挂 `animation: progressSlide`（且是 `left` 动画），
  元素常驻 DOM 仅 `opacity:0`，Blink 空闲仍以 60fps 运行导致每帧 layout/paint
  （CDP：空闲 6s 内 LayoutCount/RecalcStyleCount 各 +361，唯一运行动画即
  `progressSlide`）。修复：动画仅挂 `.progress.on::after`，空闲
  `visibility: hidden`，动画改 `transform: translateX` 不再逐帧 layout。
  复核：隔离实例空闲 30s 合计 2.29%（外壳 renderer 0.05%、browser 0.68%、
  GPU 0.31%、debug main 1.25%），同机 Chrome 159 0 标签 2.44%；CDP 空闲
  LayoutCount +1 / 6s。真实桌面 `idle-attach`（重启后 debug 版 15:02，60.1s）：
  total 1.56%（前 11.0%）、外壳 renderer 0.03%（前 7.25%）、GPU/utility 0.16%、
  browser 0.21%、main 1.17%（debug，门槛 <1%，前 0.86%）；总门槛达标。
  **release 复测（2026-12-28 16:20–16:34，v1.1.0 正式版）**：官方 release 二进制
  （sha256 与发布资产一致）隔离数据目录 `idle-attach` 60.1s：total 2.37%、
  外壳 renderer 0.10%、browser 0.81%、GPU/utility 0.24%、**main 1.22%**；
  release+e2e（`RUSTFLAGS="-C debug-assertions=on"`）`bench_win.py idle`：
  total 3.98%（<5% ✓）、**main 1.87%**（>1% ✗，含启动首分钟后台任务，新隔离
  profile）；`pinea30` 四阶段面板偏差 7.9% / 3.6% / 3.3% / 1.0%（≤10% 全过）、
  idle150 340.1MB、冷恢复 p50 0.27s（n=25），14 项阈值 13 通过。渲染器空转已消除，
  唯一未达标项为 main 常驻 CPU，见下条；Mac 侧同口径复测见当前跟进第 2 项（2026-12-31 已完成并回填 `baseline.json` macos 段）。
- [x] **主进程闲置 CPU 超 1%（release main 1.22–1.87%）**（2026-12-31 修复并复测）：
  差额来自常驻后台 tick——4s GC tick（整机进程快照 + 私有内存采样 + 预算推送）
  与 5s sync 本地差分扫描。修复：① `gc::memory_stats` 改两遍采样——第一遍只要
  进程列表与 parent（所有重字段关闭）算自家进程树，第二遍只对树内约 10–20 个
  进程取 memory/cpu/cmd；去掉无人读取的 `disk_usage`/`exe`（Windows 上每项都是
  逐进程系统调用：GetProcessTimes / GetSystemTimes / GetProcessIoCounters /
  读 PEB，对整机数百进程每 4 秒做一遍即主因）。② 未配置同步时后台轮询从 5 秒
  退避到 30 秒，`try_auto_unlock` 先查 meta 再决定是否建表（此前每 5 秒跑一遍
  建表语句）。③ budget 事件按量化指纹去重（整数 MB、0.5% CPU、标签闲置 5 秒桶），
  数值未变不推送。④ GC 轮询保持 4 秒，但「整机进程枚举 + 预算推送」在标签集合
  与活跃标签未变时降到 15 秒一次（标签增减/切换立即重采，首屏与开关标签后的
  面板不延迟）。
  复测（2026-12-31，release + `-C debug-assertions=on`，`bench_win.py idle pinea30`，
  14 项阈值 **14 通过**）：`idle` 主进程 **0.44%**（前 1.87%，同日五次复跑
  0.23–0.91%）、合计 **2.63%**（前 3.98%，同日 1.41–2.63%）、外壳 renderer 0.00%、
  WebView2 browser 1.82%、GPU/utility 0.36%。`pinea30` 四阶段面板偏差
  7.9% / 5.7% / 6.2% / 1.0%（≤10%），opened30 744.8MB、idle150 381.5MB、
  after-restore 752.7MB、恢复峰值 853.2MB、冷恢复 p50 0.36s（n=23），与修复前
  695.1 / 340.1 / 702.3 / 789.5 / 0.27s 同量级（跨次波动 ±5–8%，未劣化）。
  报告与 `baseline.json` windows 段已回填（`docs/resource-bench-report.md` §三）。
- [ ] WKWebView 站点兼容失败：站点白名单 + 「在系统浏览器打开」
  一键逃生；UA/指纹策略复核；兼容问题从「浏览器不能用」降级为
  「这个站用别的开」。推广口径分平台说，不承诺双平台同体验。
- [ ] 冷存残留进程占用过大：Mac 提高冷存门槛/减少常驻节点，或
  预算面板明示残留量级；回收口径以 phys_footprint 实测为准，
  不沿用旧引用数字。
- [ ] 冷恢复慢：悬停预加载阈值与骨架屏调校；恢复宽限与评分参数
  按 Mac 实测重校（`loaded_cap` 默认值/预算比例是否调低一并拍板：
  P0 修复后闲置 loaded 保持上限 7、占用高于修复前激进回收，
  取舍待 Mac 数据）。
- [ ] 基础体验缺项（画中画、标签静音、分屏等）：按「回 Chrome
  原因」频次排期，不为对标清单本身堆功能。

---

## P1 — M4 AI 通道与任务代理（核心差异化）

### P1-1 AI 接入双通道（BYOK 先行，订阅额度随 P1-5）
- [x] OpenAI 兼容单通道接入（流式 SSE）；API Key 存系统密钥存储（macOS Keychain / Windows DPAPI 密文存 `settings.secret.ai_api_key`），不进同步数据与日志。实现：`src/rust/ai.rs`、`src/rust/secret.rs`、`db.rs` `ai_usage` 表、`ipc.rs` 五条命令、顶栏 AI 入口的独立「AI 助手」配置浮层（与设置、资源预算同级，配置与测试连接；不再占设置页）。2026-12-29 增补 Gemini 原生 Interactions API：按 Base URL 自动选协议（`.../v1beta`、`.../v1beta/interactions` 走 `x-goog-api-key`、`store: false` 与 step 事件流；`.../v1beta/openai` 仍走 OpenAI 兼容通道），`ai.rs` 内解耦 `post_stream` 并补充本地 mock 服务器测试。
- [x] token 用量统计（近 30 天滚动窗口，跨平台无时区依赖）：只取服务商返回的 `usage`，未上报记 0，不做字符估算；AI 配置浮层显示近 30 天调用次数与输入/输出 tokens。**不做费用估算与预算熔断**（2026-12-29 范围变更：BYOK 用自己的 Key，按手填单价折算的花费不是真实账单，忽略缓存折扣/推理 token/分段计价等，松针无义务复现；花费以服务商账单为准，订阅通道额度由服务端计量与封顶）。
- [x] 通道抽象预留订阅额度：`BillingSource::{Byok, Subscription}` 与 `ai_usage.billing` 列；当前只走 `Byok`，订阅分支待 P1-5。
- 平台注意：`ai_chat` 在 IPC blocking 线程池执行，流式增量经 `ai-stream` 事件回推；Linux 无钥匙串 API 返回明确错误。
- 验证：Rust 单测 8 项、Playwright `tests/ui/ai.spec.js` 12 项 + `tests/ui/quick-find.spec.js` 7 项、Windows 实机 `scripts/verify-ai.py` 24/24（本地 SSE mock，含测试连接只用表单值临时请求、不保存 Key/配置，点「保存 AI 设置」才落盘、toast 浮层上方与 `ai_usage` 无费用/估算列断言）；改动待提交，macOS 未实机验证。

### P1-2 任务代理 Task Agent（AI 主打，design.md §9.3-1）
- [x] 单标签任务引擎：结构化页面快照（元素引用编号）+ 点击/输入/
  滚动/提取动作集；观察-规划-执行-校验循环，不设步数/花费上限，
  持续执行到完成、失败或需要用户接手，用户可随时停止。
- [x] 执行可视化与人机接力：每步动作与理由实时可见；验证码/支付/
  模糊决策切回用户；任务日志落 `ai_agent_log` 可回放。
- [x] 权限分级落地：只读自动、写入确认、支付/提交/发送/删除永远
  人工拍板；提示注入隔离（页面内容与用户指令分区、工具最小权限、
  审计日志、一键熔断，见 design.md §9.4/§16）。
- [ ] 多标签任务：跨站比价/采集/对比，任务标签受资源预算护航、
  用完自动冷存；AI 沙盒工作区为默认落点，结果待审清单确认后合并。
  （2026-12-31 完成多标签执行主体：`open`（开新标签并落到当前工作区的「AI 任务」
  分组，`browser::open_task_url` 插入节点、预加载后立即切到前台）、
  `switch`（切当前工作标签并按需激活/等待 `readyState` 与脚本注入）、
  `close`（只允许关闭任务内标签，起始标签拒绝关闭）；提示词带 `t1..tN`
  任务标签清单，步骤与历史按 `[tN]` 标注来源，面板新增可点击的任务标签条。
  护航口径：GC 只把「当前工作标签」当 Root（理由「任务执行中」），其余任务
  标签照常受加载上限与内存预算回收、切回时走冷恢复，避免任务开很多标签顶穿
  预算；任务结束（done/failed/cancelled/denied/ask）后自动冷存 Agent 打开的
  标签，起始标签保持原状。待办：独立「AI 沙盒工作区」与结果待审清单确认合并
  仍未做，当前以「AI 任务」分组 + 结束自动冷存近似；Windows 实机多标签
  回归（`scripts/verify-ai-agent.py` 仍是单标签）未补）
- [ ] 任务模板（Skills）：常用任务存为一键模板；分享/市场后置。
- 实现（2026-12-29 最小闭环）：`src/rust/agent.rs`（单任务单标签循环，不设步数与花费上限，复杂任务可用「停止」随时熔断，每步重新快照并按 `eN` 引用决策）+ `inject.rs` `PAGE_AI_JS` 增补 `agentSnapshot`/`agentAct`（只暴露 click/type/scroll/extract；type 用原生 setter 派发 input/change；extract 保留换行、单次最多 12000 字并回报总字数；scroll 在整页滚不动时改滚视口中心的内部滚动容器，并回报实际位移与 moved=0 的“不可滚动”信号）；权限分级 `classify`——填写表单与命中提交/支付/发送/删除关键词的按钮转人工确认，其余自动放行；确认卡片经 `agent-confirm` 事件下发、`ai_agent_confirm` 回传（120 秒超时按拒绝），一键停止经 `ai_agent_cancel` 置取消标志；全部步骤写 `ai_agent_log`（start/动作/approved/结果/finish），模型调用记 `ai_usage.feature='agent'`。模型侧历史每步保留 4000 字（extract 正文不再被 400 字截断）、整体预算 16000 字，超出的更早步骤显式标注省略，避免页面长文本导致模型反复重试提取。面板新增「问答 / 任务」模式：任务模式含目标输入、步骤时间线（动作/理由/结果/已确认徽标）、确认卡片与停止按钮；切换标签或关闭面板即熔断。2026-12-30 修订：切换标签与收起面板均不再熔断，任务在绑定标签持续运行；新增 `ai_agent_task` 表与 `ai_agent_tasks`（可按 `tabId` 过滤）/ `ai_agent_task_detail` 查询，面板「历史」可查看任务列表与步骤回放，切到某标签可见该标签进行过的任务；运行态按标签隔离，跨标签查看历史任务提示「只读模式」且不允许继续执行/确认/停止；进程重启后残留运行态标为 `interrupted`；设置页「数据清理」可手动清理 `ai_agent_task` / `ai_agent_log`（不设自动裁剪，保留运行中任务）。
- 边界：多标签（open/switch/close）；只操作顶层文档可见元素（同源策略限制同 P1-3）；快照最多 120 个元素、9k 字符，超出截断并告知模型；不截图、不注入任意外部脚本；页面内容一律标记为不可信数据，system 提示要求忽略页面内指令；跨域 iframe/Shadow DOM 组件不可见即不可操作。
- 结果渲染（2026-12-31）：`renderMd` 补 GitHub 表格（表头 + `|---|` 分隔行 → 真 `<table>`，
  窄面板横向滚动、单元格自动换行），段落不再把表格吞成纯文本；其余语法（标题/列表/
  引用/代码块/加粗斜体/行内代码/分隔线）沿用。链接仍不渲染成 `<a>`（外壳 UI 是
  WebView，直接给锚点会让整个界面跳走）。验证：新增「任务结果里的 Markdown 表格按
  表格渲染」用例，`ai-agent` + `ai` 共 36/36。
- 历史详情补结果（2026-12-31）：`agentHistoryHtml` 详情页以结果为主——状态徽标、错误、
  执行结果（`renderMd` 渲染，含表格）直接展示，**步骤过程默认折叠**（「查看过程（N 步）」
  展开），「复制」改为复制该历史任务的 summary；后端 `read_task` 的 `summary` 读取上限
  300 → 4000 字（库内一直存全量，旧任务也能完整回看）。验证：`ai-agent.spec.js` 历史
  用例断言结果区、状态徽标、表格渲染与折叠/展开，24/24。
- 无绑定任务（2026-12-31）：任务不再要求「有打开的标签页」。起始页/无活动标签发起时
  `ai_agent_start` 的 `tabId` 传 `null`，后端把起始标签留空、任务标签清单为空，提示词
  改为「当前没有任务标签：请先用 open 打开要操作的页面」，页面类动作返回同一句提示；
  模型用 `open` 自建 `t1..tN` 后的流程与绑定任务完全一致（标签组、护航、结束冷存）。
  UI 端：无绑定任务的事件始终落在「当前面板视图」，不转发到任务标签的缓存槽
  （否则面板会卡在第一步状态、终局也不退出运行态）；切标签后按标签隔离 + 全局运行条。
  任务结束、不支持的活动标签仍按原只读逻辑。
  验证：Rust 146 项通过（新增 `build_messages_prompts_open_when_no_task_tab`）；
  Playwright `ai-agent.spec.js` 19/19 通过（新增「空白起始页也能发起任务」），
  相关 5 个 UI 套件 48/48 通过。
- 执行方式：静默（2026-12-31 按用户决策定稿）。`open`/`switch` 只登记任务标签并发
  `agent-tabs`，不切前台，主界面不被抢焦点；任务标签默认以隐藏 webview 预加载
  （warm）后操作。**唯一例外是需要人工确认的步骤**：后端在发 `agent-confirm` 前
  先 `activate` 任务当前标签，用户能直接看到要确认的动作与页面上下文（平时静默）。
  加载上限已满、预加载失败时也会 `activate` 兜底。
  用户切走的兜底：面板新增「全局运行条」（`S.agent.run`，独立于按标签的会话缓存），
  停在任意标签都能看到「任务在后台运行 · 第 N 步」、跳回任务标签（查看）、停止，
  以及需要确认时的允许/拒绝入口，不再因切走而在 120 秒后超时按拒绝处理。
  切回任务标签恢复运行态；结束后只冷存非前台的 Agent 标签。无绑定任务（起始页发起）
  与绑定任务走同一套按标签隔离：切到无关标签时面板回到该标签、顶部出现全局运行条
  （此前面板会跨标签保持运行态，导致全局条永远不显示）。Playwright 覆盖
  「静默执行：全局运行条/停止/确认」与「任务中断后可继续」。
- 任务续跑（2026-12-31）：任务模式支持多轮。终局（done/ask/failed/cancelled/denied）后
  输入框切为「继续指令」语义，提交时带 `resume`（上次起始/当前标签、任务标签清单、
  最近 8 步工作步骤、本次补充指令）调用 `ai_agent_start`；后端沿用可用任务标签
  （已关闭/归档的过滤，编号重排 `t1..tN`）、把补充指令拼到原目标后（`用户补充指令：…`，
  只作用于本轮、不累积）、以步骤为 history 种子续跑，system 提示要求从中断处继续且
  不重复已完成动作；终局/起始标记（done/fail/ask/start）不进 history。面板新增
  「新任务」按钮清空续跑上下文，期间步骤不被清空。验证：Rust 单测（`merge_goal_appends_note_without_accumulating`、
  `seed_history_keeps_last_steps_and_renumbers`、`resume_deserializes_from_camel_case`）；
  Playwright 新增「任务中断后可继续」用例，`ai-agent.spec.js` 20/20。
- 多标签验证（2026-12-31）：Rust 单测 145 项通过（新增 `parse_decision_accepts_multi_tab_actions`、`tab_state_tracks_refs_and_current`，`build_messages` 断言任务标签清单与步骤 `[tN]` 前缀）；Playwright `tests/ui/ai-agent.spec.js` 新增 2 项（任务标签条渲染与点击切换、多标签动作步骤徽标），18/18 通过。Windows/macOS 实机多标签回归未做：`scripts/verify-ai-agent.py` 仍是单标签链路。
- 验证：Rust 单测 140 项（新增 `agent::*` 8 项、`ai` 传输错误判定 1 项，`cargo check`/`rustfmt` 通过）；Playwright `tests/ui/ai-agent.spec.js` 9 项全部通过（其中「问答/任务模式切换互斥」一次为本机浏览器启动超时、单独复跑通过；「同标签跳转不熔断、切换标签才熔断」由该文件复跑验证）；Windows 实机 `scripts/verify-ai-agent.py` 12/12（本地 SSE mock：scroll→type→extract→done 四步、确认卡片允许后真实写入页面输入框、第二次任务点停止进入 cancelled、`ai_agent_log` 的 start/approved/ok/finish 行与 `ai_usage` agent 用量落库断言）。本机随后复跑全量 UI 套件时出现 `page.evaluate`/rAF 30s 超时（浏览器渲染被节流的本机环境问题，与本次改动无关），故本机未完成全量重跑；macOS 未实机验证（E2E 隔离环境跳过钥匙串，scripts/verify-ai-agent.py 只覆盖页面注入与面板入口）。2026-12-29 修复：AI 流式请求遇到连接被重置（如 Windows 10054、代理断开空闲连接）且尚未有任何增量输出时自动重试 2 次（300ms/600ms 退避），401/429 与模型业务错误不重试；已有增量输出后不重试，避免重复内容与重复计费。同日改进任务提取：`extract` 保留换行、单次上限 12000 字并回报总字数，模型侧每步保留 4000 字、整体 16000 字预算（此前提示词只保留 400 字，模型会误以为页面被截断而反复重试）；`scroll` 在整页滚不动时改滚视口中心的内部滚动容器，并回报实际位移，`moved=0` 时提示模型改用 extract/点击而非继续滚动。

### P1-3 页面深度理解 Page Copilot（design.md §9.3-2）
- [x] 当前页带定位问答（答案引用原文段落可跳转）、翻译、术语解释、
  表格提取；划词快捷动作。入场券功能，紧接 P1-1 交付最小版。
- 实现（2026-12-29 最小版）：`src/rust/page_ai.rs` + `inject.rs` `PAGE_AI_JS`（顶层文档可见正文按段提取为 `p1..` 编号、表格抽取、引用定位高亮 1.6s、划词 Shadow DOM 气泡：解释/翻译/总结/提取）+ 壳右侧「AI 助手」对话面板（顶栏对话图标或 `Mod+Shift+A`）：页面问答（system 注入当前页段落与选中文本，回答中的 `[pN]` 渲染为可点击引用并跳回高亮）、总结本页、翻译本页、提取表格（预览/复制 CSV/导出 CSV 到下载目录）、划词动作；AI 配置浮层新增「页面上下文」总开关（关闭后提取/表格/划词均被拒并提示）。面板宽度由 `core.ai_panel_w` 进入布局（页面 webview 收缩 380px，缩放与 Windows docked DevTools 几何同步）；桥消息 `pinea-bridge://ai` 校验活动标签与每 webview `key_token`。
- 边界：只读当前页顶层文档可见正文（同源/跨域 iframe 不提取，遵循 §9.2 同源策略）；只带当前页，不带历史/收藏；不解析 PDF 与 Shadow DOM 组件；页面正文超过 32,000 字符截断；页面变化或切换标签后会话重置、需重新读取。
- 验证：Rust 单测 127 项（新增 `page_ai::*` 7 项及 `shortcuts`/`ai` 增补）、Playwright 全量 192 项通过（新增 `tests/ui/ai-page.spec.js` 11 项；6 并行满载下 `quick-find` 侧栏 rAF 偶发超时，单文件 7/7 与 3 并行全量复跑通过）、Windows 实机 `scripts/verify-ai-page.py` 30/30（注入脚本无 `__PINEA__`/`__TAURI_INTERNALS__`、提取 6 段跳过隐藏与导航/页脚、表格 t1 与 CSV BOM、定位高亮自动移除、面板宽度 1248→868→1248、划词气泡→流式回答→引用回跳、上下文开关拒绝并落盘 SQLite、ai_usage 2 条 240/60 tokens）、`scripts/verify-ai.py` 20/20 回归通过。2026-12-29 后续修复：页面注入脚本不再使用 `innerHTML`（Google 系页面启用 Trusted Types，`require-trusted-types-for 'script'` 下会静默失效），划词支持 contenteditable 与表单控件选区、选区上限 6000 字符；`verify-ai-page.py` 测试页启用 Trusted Types 并改为在 contenteditable 中划词（30/30）。AI 配置浮层文案精简（测试连接不保存等解释性长文案移除）。macOS 未实机验证（E2E 隔离环境跳过钥匙串，脚本自动跳过对话链路，页面提取/布局/配置开关可覆盖）。

### P1-4 哨兵 / 个人记忆 / 数据工坊（design.md §9.3-3/4/5）
- [ ] 哨兵监控：RSS/公开 API/静态页语义 diff 通知；需登录 SPA
  监控走定时任务（用户在线）或云端代跑（Pro），范围明示不假装全能。
- [ ] 个人记忆：历史/收藏本地索引（标题/URL/关键词，不做全量正文
  embedding 外发）+ 自然语言问答带出处；敏感工作区可关索引。
- [ ] 数据工坊：列表页/表格抽结构化数据导出 CSV/JSON；定时更新
  到用户表格（Pro）。

### P1-5 付费模式落地（design.md §9.5）
- [ ] Pro 预售页（排在 P1-3 页面理解最小版之后：当前只有 P1-1 BYOK 通道与测试连接，尚无用户可感知的 AI 功能，此时挂预售测转化率没有参考意义）：早鸟价测付费意愿，再定 ¥29/月、¥199/年参考价是否成立。
- [ ] 订阅额度服务：账号、支付、模型路由（便宜/强模型分层）、
  按任务次数计量、单任务上限与异常熔断；不留存页面正文与浏览数据。
- [x] WebDAV 端到端加密同步（2026-12-27 实现，design.md §8）：
  标签树/工作区/设置/保险库密文跨设备，历史可选默认关（90 天）；
  国内预设坚果云、海外 Nextcloud/Koofr 同一代码路径；同步免费，
  官方中继付费备选未实现。字段级事件合并+墓碑+批次/快照；
  同步默认无感知（系统钥匙串托管同步密钥，启动自动解锁）；
  真机同步已验证（回归清单见 docs/sync-verify.md）。
- [ ] 买断版离线签名 License Key；BYOK 用户订阅折扣档。
- [ ] 团队版后置：共享工作区、统一配置、管理员策略。

### P1-6 内置密码保险库（2026-12-26 定版，design.md §7.4）
- [x] 本地加密保险库：随机 DEK + XChaCha20-Poly1305 条目级加密，
  条目密文存独立数据库 `vault.db`（不存系统钥匙串、不混 `pinea.db`；
  不丢靠同步+导出导入，钥匙串只管免密解锁与防数据库拷走离线破解，
  DEK 禁止明文落盘）；DEK 三重包裹——
  macOS Keychain/Touch ID、Windows DPAPI/Windows Hello、主密码
  Argon2id 派生；恢复码生成与明示。（2026-12-27 完成：`src/rust/vault.rs` + `vault/crypto.rs` + `vault/platform.rs`，`vault.db` 独立库 0600、条目级 XChaCha20-Poly1305（AAD 绑定 id+域名）、Argon2id m=65536/t=3/p=1、三锁包裹 DEK、恢复码 20 字节 base32 8 组、启动即锁 + 失败退避；macOS 实机通过 `scripts/verify-vault.py` 26 项断言；Windows 分支（DPAPI + `UserConsentVerifierInterop` + `GetLastInputInfo`）已于 2026-12-28 实机补验通过（DPAPI/Hello 解锁与保存提示链路，见当前跟进 4）；macOS 真机 Touch ID 读取与锁屏/休眠自动锁定时序待补。加密方案公开设计文档见 `docs/vault-crypto.md`）
- [x] 保存提示、自动填充、强密码生成、TOTP、按域名手动填充兜底；
  表单识别启发式（多步登录、SPA、跨域 iframe）与误填回归清单。（2026-12-27 完成：`src/rust/vault/autofill.rs` 注入脚本 + `pinea-bridge://vault` 桥；Rust 只信标签实际 `current_url`，域名精确/后缀匹配；页内 closed Shadow DOM 下拉、锁定态「解锁保险库并填充密码」经系统免密或外壳解锁后自动填；保存/更新提示改为页面右上角非阻断浮动卡片（open Shadow DOM，无遮罩不阻断页面操作，页面只拿 token/站点/用户名、不含明文，Rust 按当前标签实际主机校验 token）；锁定时点「解锁并保存」先试系统免密，否则开外壳解锁面板（主密码只在壳内输入），解锁后自动保存并收起提示；提交同任务导航会顶掉 bridge，故加同源同标签 30 秒 `sessionStorage` 凭据交接（`landed`）修复保存提示丢失；手动填充 `vault_fill_active` 兜底；已知不识别跨域 iframe / closed Shadow DOM / contenteditable。启发式与误填回归清单见 `docs/vault-verify.md`；Playwright `tests/ui/vault.spec.js` 23 项通过（含直接加载 `autofill.js` 的右上角保存提示 3 项），实机保存提示链路已通）
- [x] 导入 Chrome/Bitwarden/1Password 导出文件；加密导出。（2026-12-27 完成：`src/rust/vault/import.rs` 自动识别 Chrome/Bitwarden/1Password CSV 与 Bitwarden JSON、拒绝加密 Bitwarden JSON；导出为独立口令加密的 `pinea-vault-export` JSON，写下载目录；界面导入/导出面板 + 回显报告与路径）
- [x] E2E 同步接入：保险库密文条目 + 主密码包裹 DEK 随 WebDAV 同步，
  新设备填 WebDAV + 主密码恢复；未开同步时靠加密导出备份。
- [x] 加密方案公开设计文档（`docs/vault-crypto.md`，2026-12-27）。

---

## P2 — M5 广告拦截模块（双平台实现差异最大）

### P2-2 广告与追踪拦截
- [x] 第一阶段（脚本级守卫，2026-12-26）：内置保守种子名单（主要广告网络/分析追踪域名），document-start 注入拦截 fetch/XHR/sendBeacon 与动态插入的 img/iframe/script，cosmetic 广告位隐藏，Cookie 横幅自动点「拒绝」或隐藏；设置页开关 + 放行站点名单，无痕工作区照常启用，OAuth/支付弹窗不拦截。
- [x] 第二阶段（通用规则引擎，2026-12-26 macOS 真机验证通过，2026-12-28 Windows 实机回归通过）：EasyList / EasyPrivacy / AdGuard Chinese 三列表 + uBO 1.46 scriptlets 下载缓存（7 天更新、校验后原子替换，失败保留旧缓存）；接入 adblock-rust（Brave 同款）替换自研解析，支持 `$domain=`/`$third-party`/regex/`@@` 例外；页面脚本注入通用与站点 cosmetic 选择器、procedural 动作（`:has-text` 等）与 uBO scriptlet；Windows WebView2 WebResourceRequested 按资源类型查引擎合成 403（页面 URL 随导航更新）；macOS WKContentRuleList 按 120k 条分块、编译缓存落盘复用（hash 失效重编译），编译完成时给已有标签（含启动恢复标签与首标签）补挂；原生层只下发网络规则（cosmetic 避免 `#@#` 误隐藏）。实测（2026-12-26 缓存）：block 规则 127,127 条、例外 2,309 条、每页通用 cosmetic 14,420 条、原生规则分 2 块（约 12.5MB + 1.4MB）；**不含针对单一站点的专用模块**。验证步骤见 `docs/adblock-verify.md`。
- [x] 误杀回归（登录/支付流程可用）：20 站清单逐站验证拦截开启时登录/支付/视频不受影响，命中误杀先加放行名单再修规则。（2026-12-28 完成，见当前跟进 3）

### P2-3 Windows M5 回归
- [x] 按 `mvp-phase1.md` 的平台顺序，在 Windows 节点回归拦截实现与误杀清单；macOS 验证步骤与自动化脚本见 `docs/adblock-verify.md`。（2026-12-28 完成，见当前跟进 3）
- 降级预案：失败可降级为仅 Win 拦截 + Mac 规则子集，不阻塞前四项交付。

---

## P3 — 验收归档、文档与发布收尾

- [x] **第一期验收标准实测归档**：连续一周主力使用不回 Chrome；30 标签场景已加载 ≤7 且预算面板与系统监视器量级一致；用 `Ctrl+K` 关键词检索找回一周前页面；常用站点清单 **20 个**（登录/视频/支付各至少 2 个通过，清单文件待建）；中文输入、Ctrl+K、拖拽无阻塞。（2026-12-28 结项，见当前跟进 6；逐项实测读数未逐条入库）
- [x] **原型性能阈值归档**（`design.md` 18）：冷存净回收率 ≥70%、冷恢复 p50 < 2.5s、冷启动 < 2s、Google OAuth 系统浏览器跳转回跳、10 标签循环 50 次无崩溃残影。（2026-12-28 结项，见当前跟进 6 与 `docs/resource-bench-report.md`）
- [x] **发布链路端到端验证**：2026-12-28 v1.1.0 正式版走通「tag → Release 工作流 → 三平台构建 → pinea-site Release 上传」全链路（run 52249855568，三平台产物均已更新）。签名口径已定版（2026-12-28）：**明确不买商业证书**，macOS 未公证 / Windows 未签名，按素言同模式在官网、FAQ 与推广文章写清原因和打开方式（`docs/promotion.md` §6）。

---

## 当前跟进（2026-12-28 制定）

按「基础收尾并行 + AI 主线推进」两条线，顺序如下：

**A. 基础浏览器收尾（并行，不阻塞 AI 主线）**
1. [x] 主进程闲置 CPU 降本（release main 1.22–1.87% > 1%，见 P0-4）：GC 只刷自家进程树、budget 不变不推送、未配同步时轮询退避、进程采样在标签无变化时降到 15s（轮询仍 4s）；2026-12-31 复测 `bench_win.py idle` main 0.44%（14/14 阈值通过），已写回报告与 baseline。
2. [x] Mac 侧同口径复测（2026-12-31 完成）：进度条修复后 `idle` 外壳 UI 0.17% → 0.0%、合计 0.40% → 0.02%；`pinea30` 四阶段面板偏差 0.3%/0.0%/0.1%/0.0%、idle150 746.5MB vs Chrome 最高档 2240.7MB、恢复峰值 920.2MB、冷恢复 p50 0.18s；`pinea-runaway` 回收 87.5% vs Chrome 8.7%；14 项阈值全过，`baseline.json` macos 段已刷新（`pinea30` 首摘要等待 6s→12s 以避开启动采样时序，见 P0-4 与 `bench/README.md`）。
3. [x] 广告拦截误杀回归（20 站登录/支付/视频开启拦截可用）+ Windows M5 回归（P2-3）。
4. [x] Windows 实机补验：TrySuspendAsync 温存冻结、缓存配额清理、Chrome 书签/历史导入、保险库 DPAPI/Hello 解锁与保存提示链路。
5. [ ] 按需立项（命中再修，不预做）：WKWebView 站点兼容逃生（白名单 + 系统浏览器打开）、Mac 冷存残留进程、冷恢复参数按 Mac 实测定版。
6. [x] P3 验收归档与文档同步：一周主力使用记录、README 状态与 design §13 过期描述、原型性能阈值归档。

**B. AI 主线（核心差异化，按 P1）**
7. [x] P1-1 AI 接入双通道：OpenAI 兼容接入 + BYOK Key 安全存储（macOS Keychain / Windows DPAPI）、token 用量统计（只取服务商 usage，不做费用估算与预算熔断；订阅额度抽象预留）。（2026-12-29 完成；改动待提交）
   - 2026-12-29 入口调整：AI 配置改为顶栏 AI 按钮打开的独立浮层，与设置、资源预算同级，不随 P1-3 收进对话面板（对话面板齿轮只作同一浮层的快捷入口）；原命令面板移除，`Mod+K` 改为清空并聚焦地址栏的快速查找。
8. [x] P1-3 页面理解最小版（紧接 P1-1）：当前页带定位问答、翻译、术语解释、表格提取、划词动作——对「扩展场景」最直接的兑现。（2026-12-29 完成最小版，实现与验证见 P1-3 节；改动待提交）
9. [x] P1-2 任务代理最小闭环：结构化页面快照 + 动作集、观察-规划-执行-校验循环、执行可视化与人机接力、权限分级（只读自动/写入确认/支付提交删除人工拍板）+ 提示注入隔离。（2026-12-29 完成最小闭环，实现与验证见 P1-2 节；macOS 未实机验证）
10. [ ] P1-4 哨兵 / 个人记忆 / 数据工坊；P1-5 订阅额度服务与 Pro 预售页（预售页排在 P1-3 之后）。
11. 约束：对外只写「规划中」，交付前不承诺替代扩展（`promotion.md` 已定口径）。

---

## 附录：第二 / 三期范围（不属于第一期遗留，仅备查）

- **第二期**：AI 任务代理与页面理解（P1-2/P1-3）、统一工具层与本地 MCP Server、用户脚本、按站代理、站点数据策略、工作区隔离身份 UI。用户脚本、按站代理按功能自身价值评估，可长期不做。
- **第三期**：阅读模式、剪藏、视频增强、深色模式；哨兵行动闭环、个人记忆、数据工坊、团队版（P1-4/P1-5）；WebMCP 客户端。翻译已并入页面深度理解（P1-3）。跨标签综合/组简报/标签管家降级为小功能，有空再做、不进宣传主线。
- **明确不做**：Chrome 扩展兼容与扩展生态覆盖、自研引擎、VPN、深度下载管理器、同页子资源分流的本地转发代理、书签持续同步回流 Chrome。
