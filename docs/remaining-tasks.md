# 松针 Pinea — 剩余任务清单（按优先级）

> 基线日期：2026-12-25｜M1 已完成，当前版本 `v1.1.0`。2026-12-25 追加：AI 场景与付费模式定版（design.md §9.3/§9.5）、Mac 真机基础浏览体验对标 Chrome 测试（P0-4）。
> 依据：`docs/mvp-phase1.md`（2026-12-19 定版）、`docs/design.md`、`README.md`、当前源码与工作日志。
> 维护方式：完成一项将 `[ ]` 改为 `[x]` 并补日期/提交号；范围或优先级变更先改本文档再施工。
> 强制约定：所有新增功能与问题修复必须同时覆盖 Windows + macOS；无法跨平台时须在代码注释与交付说明中明确指出平台/版本下限及降级行为。

---

## 已落地基线（避免重复梳理）

- **M1 浏览外壳**：垂直侧栏 + 顶栏地址栏；多子 WebView 标签（打开/切换/关闭、hide 温存、冷存销毁恢复）；前进/后退/刷新/页内查找/缩放/全屏/标准快捷键；下载目录可指定（默认系统下载目录/Pinea，可选每次询问保存位置）+ 完成通知（带打开文件/所在文件夹动作）+ 风险分级提示；权限默认策略（通知拒绝、摄像头/麦克风/定位按 origin 询问、第三方 Cookie 沿用各平台引擎默认跟踪防护，不全局拦截）；会话恢复；无痕工作区（PR #19 已合并）。
- **M2 主体**：两级树（工作区 → 标签组 → 节点；收藏组内可带可折叠书签目录节点）、内置默认分组/收藏/已归档组；Ctrl+D 收藏与 Chrome 导入书签统一落「收藏」，关闭收藏标签仍回收藏；活跃/温存/冷存/归档状态流转、已保留节点关闭即归档、普通标签进历史表；去重键（工作区 + profile + 规范化 URL）与强制新建入口；SQLite 持久化；组的标签总数/活跃数统计。
- **M3 主体**：隐藏 3 分钟温存 / 15 分钟冷存 / 已加载标签硬上限（默认 7，可调 2–24）；GC Roots（当前/固定/音视频/未提交输入/下载中/白名单）；预算面板（应用自身与标签页进程拆分、按状态计数）；冷存超 7 天自动归档；滚动位置尽力保存。
- **测试基线**：Rust 单测 96 项、Node 单测 19 项、Playwright UI 140 项；CI 在 ubuntu/windows/macos 三平台跑 Rust 单测，ubuntu 跑前端测试（macOS 本机跑整套 UI 用例时，18 项按 `Ctrl` 修饰键编写的快捷键用例因平台修饰键映射不同不通过，属既有环境差异）。

---

## P0 — 地基收尾与平台欠账（下一阶段最先做）

### P0-1 M2 数据层收尾
- [x] **Chrome 书签与历史导入**：一次性导入（不回流），去重键与现有 `norm_url` 对齐，历史按 `history_days` 裁剪；无痕工作区内不可触发。（2026-12-25 完成：`src/rust/chrome_import.rs` + 设置页「从 Chrome 导入」卡片；书签文件夹以收藏组 `kind='folder'` 目录节点保留；支持导入 Chrome 导出的 HTML 书签文件；macOS TCC 拒绝读取时提供「打开系统设置」一键引导；macOS 改用固定证书签名后磁盘授权可跨版本保留，签名变化时启动自动清理失效授权；Windows 实机回归待补）
  - 展示落点：松针不设独立书签栏/书签管理器，书签即节点上的收藏标记。历史直接写入 `history` 表（不进树），走现有历史面板（`Ctrl+H` / `⌘Y`，按天分组、搜索、删除）与 `Ctrl+K`/地址栏建议；书签以 `retained=1`、`state='archived'` 节点落在普通工作区「收藏」组（与 Ctrl+D 同一落盘路径），并保留 Chrome 书签文件夹层级为可折叠的 `kind='folder'` 目录节点（只做归类，不参与加载/GC/会话恢复，不新增独立界面）；侧栏收藏组内带星标、不占已加载标签，点击经 `open_archived` 变回默认分组的冷标签，关闭后自动归档回收藏。导入完成给成功条数提示。
  - 实现注意：Chrome 书签同时读 `Bookmarks` 与账号书签 `AccountBookmarks`（新版 Chrome 可能只写账号文件），都为空时才用 `Bookmarks.bak` 兜底；Chrome 历史 `visit_time` 为 1601 起算的 WebKit 微秒时间戳，需换算毫秒，且 `visits.url` 是 `urls.id` 的外键，必须 join `urls` 取真实 URL；批量导入直接插入，不经过 `record_history` 的 30 分钟合并去重；书签去重键复用 `workspace_id + profile='default' + norm_url + retained=1`；无痕工作区内不提供导入入口；导出 HTML 书签文件走 `parse_bookmark_html`（Netscape 格式），与直读 Chrome 共用同一套目录重建与去重落盘逻辑。
- [x] **组级内存估算**：在组标题或预算面板呈现每组的内存估算，标注估算成分（引擎不提供按标签精确记账，见 `design.md` 4.3）；与现有全局进程组归账口径一致。（2026-12-25 完成：`BudgetView.group_mem` 把「标签页占用」按已加载标签数均摊到各组，预算面板新增「分组内存估算」卡片，标注该口径只做相对参考；组内计数排除目录节点与归档节点；无痕工作在普通工作区只暴露数量与估算值，不泄露标题/域名）
  - 说明：引擎按站点隔离渲染进程，同一进程可能服务同站多个标签，因此组内数字是均摊估算而非实测；每站点资源档案（`design.md` 4.3）仍未做，后续可在此卡片上叠加实测缓存占用。
- 平台注意：导入逻辑在 Rust 侧；macOS/Windows 的 Chrome 配置文件路径不同，需分别处理并实测。

### P0-2 M3 GC 与冷标签体验补齐
- [x] **温存冻结落地**：Windows 接入 WebView2 `TrySuspendAsync`；macOS 按 `design.md` 4.1 缩短或跳过温存档（WKWebView 冻结能力弱）。当前仅做状态标记，无实际冻结增量。（2026-12-25 完成：Windows 隐藏标签进入温存时调用 `ICoreWebView2_3::TrySuspendAsync`，激活或导航前 `Resume`；GC Roots（播放中、会议占用、未提交输入、下载中、固定、白名单）一律不进温存档，避免冻结打断音视频；已冻结标签跳过 12 秒一次的页面探测，防止脚本求值把 WebView2 唤醒。macOS/Linux 无冻结 API，按设计跳过温存档：隐藏后直接冷存，预算面板隐藏「进入温存」并标注「系统 WebKit 无冻结 API」。Windows 实机回归待补，本地仅验证 macOS 编译与逻辑分支）
  - 平台说明：`gc::WARM_FREEZE_SUPPORTED` 是唯一的平台开关；若 WebView2 运行时过旧缺少 `ICoreWebView2_3`，冻结调用会降级为空操作并打印日志（不影响冷存与淘汰逻辑）。
- [x] **缓存配额真实执行**：`cache_quota_mb`（默认 1024MB）目前仅配置与展示，需接 WebView 数据目录清理或等效限制；双平台 API 不同（WebView2 / WKWebsiteDataStore）。（2026-12-25 完成：新增 `src/rust/cache.rs`，GC 每轮按 60 秒节流实测 WebView 数据目录占用——Windows `%LOCALAPPDATA%\cn.zhangjh.pinea`（WebView2 profile）、macOS `~/Library/WebKit/<id>` + `~/Library/Caches/<id>`（`<id>` 同时覆盖 bundle id 与开发期可执行文件名）；占用达到配额且距上次清理满 15 分钟时清 HTTP 缓存：Windows 走 CDP `Network.clearBrowserCache`，macOS 走 `WKWebsiteDataStore.removeDataOfTypes:modifiedSince:`（只传 disk/memory cache 类型），cookie、localStorage、IndexedDB 一律保留。预算面板「回收策略」新增实测占用 / 配额 / 上次清理时间，超限时标注并说明站点数据保留。Linux 只统计不清理（wry 未暴露 WebKitGTK `WebsiteDataManager`），文案标注「仅统计占用」）
  - 说明：实测值是整个站点数据目录（含本地存储），而清理只动 HTTP 缓存，因此配额是软上限——站点本地存储占满时占用不会回落，靠冷却时间避免反复清理。Windows/macOS 实机回归待补，本地仅验证 macOS 编译与单测。
- [x] **回收策略精细化**：刚恢复标签保护约 10 分钟、回访概率与重载成本评分、会议/摄像头/麦克风占用与支付流程 Root（当前 `root_reason` 以 `media` 覆盖部分场景）。（2026-12-25 完成：`Runtime.restored_at` 在冷/归档恢复时打点，`effective_idle` 用「闲置时长 − 保护加权」统一评分——恢复宽限 10 分钟、访问次数对数增长（封顶 15 分钟）、1 小时内访问过 +5 分钟、自维护后退栈 +3 分钟、已保存滚动位置 +2 分钟；定时冷存与加载上限淘汰都改按该评分排序。`PROBE_JS` 包装 `getUserMedia` 跟踪活动音视频轨道 → `会议/摄像头占用` Root；支付流程按已知支付主机名与路径段（`checkout`/`payment`/`pay`/`order`+`confirm`）判定，且只在最近 30 分钟使用过时生效，避免废弃结算页永久占内存。预算面板文案标注恢复宽限）
  - 说明：评分未含「每标签内存」项——引擎无法归账（见 `design.md` 4.3），内存维度只由预算面板呈现；屏幕共享（`getDisplayMedia`）暂未纳入占用检测。
- [x] **冷标签交互体验**：悬停约 300ms 预加载、点击恢复骨架屏；悬停 AI 摘要文本显示依赖 P1-2，可先预留字段。（2026-12-25 完成：侧栏冷标签行悬停 300ms 后 `preload_tab` 在后台建好隐藏的页面 webview（状态置 `warm`，受已加载上限约束，归档标签跳过，同一标签只预加载一次）；点击恢复时页面 webview 在首个文档就绪前保持隐藏、内容区显示骨架屏（`#stage-skeleton`），`on_load_finished` 再显示并聚焦，另有 2 秒兜底避免引擎漏报加载完成导致骨架屏卡死。悬停卡片保留原有 380ms 弹出。同日 P1-2/P1-3 取消，悬停 AI 摘要一并作废，不预留字段）
  - 说明：预加载会把标签计入「已加载」，预算面板的已加载数与组内存估算随之变化，与 GC 口径一致（同一套 warm/cold 阈值与评分回收）。
- 平台注意：Windows 在 M3 节点需回归 GC 行为；macOS 冷存后残留 WebContent 进程无法主动杀，预算面板须标注回收滞后（Windows 销毁即回收）。

### P0-3 macOS 实机验收欠账
- [x] **M1 全量 macOS 真机验收**：近期 UI/字号/缩放/无痕等改动均标注「未做 macOS 实机验证」，需在 Mac 上逐项复核（快捷键走 `shortcuts.rs`、缩放走 `pageZoom` 需 macOS 11+、权限三项、IME、Cookie、下载、会话恢复）。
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
  `docs/resource-bench-report.md`）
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
20 站全部可用，见上方勾选项。）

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
  唯一未达标项为 main 常驻 CPU，见下条；Mac 侧 0.17% 复测仍待做。
- [ ] **主进程闲置 CPU 超 1%（release main 1.22–1.87%）**：差额来自常驻后台
  tick——4s GC tick（进程树枚举 + 私有内存采样 + 预算推送）与 5s sync 本地
  差分扫描；验收主进程 `bench_win.py idle` main <1% 且不劣化 `pinea30` 四阶段。
  降本方向（先做前两项）：① GC 只刷新自家进程树、避免全量进程快照/重复
  QueryInformationProcess；② budget 未变化不推送、预算 chip 用 textContent
  局部更新；③ 评估 tick 间隔（4s/5s 按负载退避）与启动首分钟错峰（adblock
  规则编译/下载与更新检查不叠加在首采样窗口）。复测后写回报告与 baseline。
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
- [ ] OpenAI 兼容单通道接入；API Key 存系统钥匙串（Win Credential Manager / macOS Keychain），不进同步数据与日志。
- [ ] token 与花费计数、月度预算熔断；设置页展示用量与熔断状态。
- [ ] 通道抽象预留订阅额度：同一调用层支持 BYOK Key 与订阅额度
  两种计费来源（design.md §9.1/§9.5），避免后加订阅时重构。
- 平台注意：钥匙串实现双平台不同；网络请求走独立工作线程，不阻塞 UI 事件循环（`design.md` 19）。

> **2026-12-25 范围变更：原 P1-2「冷存摘要与索引」、P1-3「语义搜索与降级」不做。**
> 依据：用户明确表示无此需求（不是优先级延后）。关键词检索已由现有 `Ctrl+K` / 地址栏建议 / 历史面板的 SQLite `LIKE` 覆盖，日常找回够用；摘要与 embedding 带来的调用成本、「页面正文外发模型」的隐私代价，换不来相称收益。
> 影响：冷标签悬停卡片不再显示 AI 摘要（也不再预留摘要字段），M4 只剩 BYOK 通道本身。`design.md` / `mvp-phase1.md` 里仍把摘要/语义搜索写作第一期范围的段落，按 P3「文档同步」一并对齐，不再作为开发依据。

### P1-2 任务代理 Task Agent（AI 主打，design.md §9.3-1）
- [ ] 单标签任务引擎：结构化页面快照（元素引用编号）+ 点击/输入/
  滚动/提取动作集；观察-规划-执行-校验循环，单任务步数与花费上限。
- [ ] 执行可视化与人机接力：每步动作与理由实时可见；验证码/支付/
  模糊决策时切到用户面前确认；任务日志可回放。
- [ ] 权限分级落地：只读自动、写入确认、支付/提交/发送/删除永远
  人工拍板；提示注入隔离（页面内容与用户指令分区、工具最小权限、
  审计日志、一键熔断，见 design.md §9.4/§16）。
- [ ] 多标签任务：跨站比价/采集/对比，任务标签受资源预算护航、
  用完自动冷存；AI 沙盒工作区为默认落点，结果待审清单确认后合并。
- [ ] 任务模板（Skills）：常用任务存为一键模板；分享/市场后置。

### P1-3 页面深度理解 Page Copilot（design.md §9.3-2）
- [ ] 当前页带定位问答（答案引用原文段落可跳转）、翻译、术语解释、
  表格提取；划词快捷动作。入场券功能，与 P1-1 同期交付最小版。

### P1-4 哨兵 / 个人记忆 / 数据工坊（design.md §9.3-3/4/5）
- [ ] 哨兵监控：RSS/公开 API/静态页语义 diff 通知；需登录 SPA
  监控走定时任务（用户在线）或云端代跑（Pro），范围明示不假装全能。
- [ ] 个人记忆：历史/收藏本地索引（标题/URL/关键词，不做全量正文
  embedding 外发）+ 自然语言问答带出处；敏感工作区可关索引。
- [ ] 数据工坊：列表页/表格抽结构化数据导出 CSV/JSON；定时更新
  到用户表格（Pro）。

### P1-5 付费模式落地（design.md §9.5）
- [ ] Pro 预售页先行测付费意愿（早鸟价、转化率即定价信号），
  再定 ¥29/月、¥199/年参考价是否成立。
- [ ] 订阅额度服务：账号、支付、模型路由（便宜/强模型分层）、
  按任务次数计量、单任务上限与异常熔断；不留存页面正文与浏览数据。
- [x] WebDAV 端到端加密同步（2026-12-27 实现，design.md §8）：
  标签树/工作区/设置/保险库密文跨设备，历史可选默认关（90 天）；
  国内预设坚果云、海外 Nextcloud/Koofr 同一代码路径；同步免费，
  官方中继付费备选未实现。字段级事件合并+墓碑+批次/快照；
  同步默认无感知（系统钥匙串托管同步密钥，启动自动解锁）；
  真机坚果云实测待补（见 docs/sync-verify.md）。
- [ ] 买断版离线签名 License Key；BYOK 用户订阅折扣档。
- [ ] 团队版后置：共享工作区、统一配置、管理员策略。

### P1-6 内置密码保险库（2026-12-26 定版，design.md §7.4）
- [x] 本地加密保险库：随机 DEK + XChaCha20-Poly1305 条目级加密，
  条目密文存独立数据库 `vault.db`（不存系统钥匙串、不混 `pinea.db`；
  不丢靠同步+导出导入，钥匙串只管免密解锁与防数据库拷走离线破解，
  DEK 禁止明文落盘）；DEK 三重包裹——
  macOS Keychain/Touch ID、Windows DPAPI/Windows Hello、主密码
  Argon2id 派生；恢复码生成与明示。（2026-12-27 完成：`src/rust/vault.rs` + `vault/crypto.rs` + `vault/platform.rs`，`vault.db` 独立库 0600、条目级 XChaCha20-Poly1305（AAD 绑定 id+域名）、Argon2id m=65536/t=3/p=1、三锁包裹 DEK、恢复码 20 字节 base32 8 组、启动即锁 + 失败退避；macOS 实机通过 `scripts/verify-vault.py` 19 项断言；Windows 分支（DPAPI + `UserConsentVerifierInterop` + `GetLastInputInfo`）仅在独立最小 crate 做类型检查，实机回归待补；macOS 真机 Touch ID 读取与锁屏/休眠自动锁定时序待补。加密方案公开设计文档见 `docs/vault-crypto.md`）
- [x] 保存提示、自动填充、强密码生成、TOTP、按域名手动填充兜底；
  表单识别启发式（多步登录、SPA、跨域 iframe）与误填回归清单。（2026-12-27 完成：`src/rust/vault/autofill.rs` 注入脚本 + `pinea-bridge://vault` 桥；Rust 只信标签实际 `current_url`，域名精确/后缀匹配；页内 closed Shadow DOM 下拉、锁定态「解锁保险库并填充密码」经系统免密或外壳解锁后自动填；保存/更新提示改为页面右上角非阻断浮动卡片（open Shadow DOM，无遮罩不阻断页面操作，页面只拿 token/站点/用户名、不含明文，Rust 按当前标签实际主机校验 token）；锁定时点「解锁并保存」先试系统免密，否则开外壳解锁面板（主密码只在壳内输入），解锁后自动保存并收起提示；提交同任务导航会顶掉 bridge，故加同源同标签 30 秒 `sessionStorage` 凭据交接（`landed`）修复保存提示丢失；手动填充 `vault_fill_active` 兜底；已知不识别跨域 iframe / closed Shadow DOM / contenteditable。启发式与误填回归清单见 `docs/vault-verify.md`；Playwright `tests/ui/vault.spec.js` 23 项通过（含直接加载 `autofill.js` 的右上角保存提示 3 项），实机保存提示链路已通）
- [x] 导入 Chrome/Bitwarden/1Password 导出文件；加密导出。（2026-12-27 完成：`src/rust/vault/import.rs` 自动识别 Chrome/Bitwarden/1Password CSV 与 Bitwarden JSON、拒绝加密 Bitwarden JSON；导出为独立口令加密的 `pinea-vault-export` JSON，写下载目录；界面导入/导出面板 + 回显报告与路径）
- [ ] Bitwarden 可选桥接保留（存量用户不强制迁移）。（本轮未做：存量用户先走导出导入迁移；导出不设限，用户随时可带数据走）
- [x] E2E 同步接入：保险库密文条目 + 主密码包裹 DEK 随 WebDAV 同步，
  新设备填 WebDAV + 主密码恢复；未开同步时靠加密导出备份。
- [ ] Passkey 走系统 WebAuthn；信用卡/地址填充、弱密码检查后置；
  移动端、家庭共享、泄露监测不做或远期（不要求用户全平台用松针）。（未做，按定版后置）
- [ ] 同步上线前外部安全审计；加密方案公开设计文档。（加密方案公开设计文档已完成：`docs/vault-crypto.md`（2026-12-27）；外部安全审计未做，同步上线前进行）

---

## P2 — M5 广告拦截模块（双平台实现差异最大）

### P2-1 模块三档配置框架
- [ ] 建立「所有 / 条件适用 / 手动 / 关闭」四态激活配置与能力白名单（网络拦截、脚本注入、读页面、系统动作），支持资源面板单独记账与一键熔断；后续模块复用此框架。

### P2-2 广告与追踪拦截
- [x] 第一阶段（脚本级守卫，2026-12-26）：内置保守种子名单（主要广告网络/分析追踪域名），document-start 注入拦截 fetch/XHR/sendBeacon 与动态插入的 img/iframe/script，cosmetic 广告位隐藏，Cookie 横幅自动点「拒绝」或隐藏；设置页开关 + 放行站点名单，无痕工作区照常启用，OAuth/支付弹窗不拦截。
- [x] 第二阶段（通用规则引擎，2026-12-26 macOS 真机验证通过、Windows 实机待验）：EasyList / EasyPrivacy / AdGuard Chinese 三列表 + uBO 1.46 scriptlets 下载缓存（7 天更新、校验后原子替换，失败保留旧缓存）；接入 adblock-rust（Brave 同款）替换自研解析，支持 `$domain=`/`$third-party`/regex/`@@` 例外；页面脚本注入通用与站点 cosmetic 选择器、procedural 动作（`:has-text` 等）与 uBO scriptlet；Windows WebView2 WebResourceRequested 按资源类型查引擎合成 403（页面 URL 随导航更新）；macOS WKContentRuleList 按 120k 条分块、编译缓存落盘复用（hash 失效重编译），编译完成时给已有标签（含启动恢复标签与首标签）补挂；原生层只下发网络规则（cosmetic 避免 `#@#` 误隐藏）。实测（2026-12-26 缓存）：block 规则 127,127 条、例外 2,309 条、每页通用 cosmetic 14,420 条、原生规则分 2 块（约 12.5MB + 1.4MB）；**不含针对单一站点的专用模块**。验证步骤见 `docs/adblock-verify.md`。
- [ ] 误杀回归（登录/支付流程可用）：20 站清单逐站验证拦截开启时登录/支付/视频不受影响，命中误杀先加放行名单再修规则。
- 依赖：P2-1 模块框架仍未做，第一阶段先以设置开关+放行名单落地；后续模块复用时再抽框架。

### P2-3 Windows M5 回归
- [ ] 按 `mvp-phase1.md` 的平台顺序，在 Windows 节点回归拦截实现与误杀清单；macOS 验证步骤与自动化脚本见 `docs/adblock-verify.md`。
- 降级预案：失败可降级为仅 Win 拦截 + Mac 规则子集，不阻塞前四项交付。

---

## P3 — 验收归档、文档与发布收尾

- [ ] **第一期验收标准实测归档**：连续一周主力使用不回 Chrome；30 标签场景已加载 ≤7 且预算面板与系统监视器量级一致；用 `Ctrl+K` 关键词检索找回一周前页面；常用站点清单 **20 个**（登录/视频/支付各至少 2 个通过，清单文件待建）；中文输入、Ctrl+K、拖拽无阻塞。
- [ ] **原型性能阈值归档**（`design.md` 18）：冷存净回收率 ≥70%、冷恢复 p50 < 2.5s、冷启动 < 2s、Google OAuth 系统浏览器跳转回跳、10 标签循环 50 次无崩溃残影。
- [ ] **文档同步**：`README.md` 状态由「Phase-1 MVP 壳开发中」更新，并修正目录结构中的 `app/...` 路径（实际文件在仓库根）；`design.md` 第 13 节「MVP 范围待确认」同步为已定版状态；`design.md` / `mvp-phase1.md` 中把冷存摘要与语义搜索写作第一期范围的段落，按 P1 范围变更（2026-12-25 取消 P1-2/P1-3）删改。
- [x] **发布链路端到端验证**：2026-12-28 v1.1.0 正式版走通「tag → Release 工作流 → 三平台构建 → pinea-site Release 上传」全链路（run 52249855568，三平台产物均已更新）。签名口径已定版（2026-12-28）：**明确不买商业证书**，macOS 未公证 / Windows 未签名，按素言同模式在官网、FAQ 与推广文章写清原因和打开方式（`docs/promotion.md` §6）；自动更新替换脚本的签名与密钥离线备份仍待落实。
- [ ] **PR #19 两项非阻断问题**（按需，当前不影响体验时可维持不改）：① `finish_download` 会话墓碑未绑定 session 代数，关会话立刻重开时旧下载完成会误弹通用提示；② `cold_tab` 把三种 false 原因统一弹 Windows keeper 文案，跨平台提示不准确。

---

## 当前跟进（2026-12-28，v1.1.0 正式版发布后）

按「基础收尾并行 + AI 主线推进」两条线，顺序如下：

**A. 基础浏览器收尾（并行，不阻塞 AI 主线）**
1. [ ] 主进程闲置 CPU 降本（release main 1.22–1.87% > 1%，见 P0-4 新增项）：GC tick 只刷自家进程树、budget 不变不推送、预算 chip 局部更新、tick 退避与启动首分钟错峰；复测后写回报告与 baseline。
2. [ ] Mac 侧同口径复测：进度条修复后 `idle` 外壳 0.17% 是否同步下降 + `pinea30` 四阶段；刷新 `baseline.json` macos 段。
3. [ ] 广告拦截误杀回归（20 站登录/支付/视频开启拦截可用）+ Windows M5 回归（P2-3）。
4. [ ] Windows 实机补验：TrySuspendAsync 温存冻结、缓存配额清理、Chrome 书签/历史导入、保险库 DPAPI/Hello 解锁与保存提示链路。
5. [ ] 内置更新遗留：自动更新替换脚本签名与密钥离线备份；v1.1.0 同号重发对旧 12-25 预览版不触发升级（若发过外部预览，改发 v1.1.1 或通知重装，当前未发外部则仅记录）。
6. [ ] 按需立项（命中再修，不预做）：WKWebView 站点兼容逃生（白名单 + 系统浏览器打开）、Mac 冷存残留进程、冷恢复参数按 Mac 实测定版。
7. [ ] P3 验收归档与文档同步：一周主力使用记录、README 状态与 design §13 过期描述、原型性能阈值归档。

**B. AI 主线（核心差异化，按 P1）**
8. [ ] P1-1 AI 接入双通道：OpenAI 兼容接入 + BYOK Key 进系统钥匙串、token/花费计数与月度预算熔断（订阅额度抽象预留）。
9. [ ] P1-3 页面理解最小版（与 P1-1 同期）：当前页带定位问答、翻译、术语解释、表格提取、划词动作——对「扩展场景」最直接的兑现。
10. [ ] P1-2 任务代理最小闭环：结构化页面快照 + 动作集、观察-规划-执行-校验循环、执行可视化与人机接力、权限分级（只读自动/写入确认/支付提交删除人工拍板）+ 提示注入隔离。
11. [ ] P1-4 哨兵 / 个人记忆 / 数据工坊；P1-5 订阅额度服务与 Pro 预售页（早鸟价测付费意愿）。
12. 约束：AI 模块复用 P2-1 模块激活/预算/熔断框架；对外只写「规划中」，交付前不承诺替代扩展（`promotion.md` 已定口径）。

---

## 附录：第二 / 三期范围（不属于第一期遗留，仅备查）

- **第二期（第一期明确不做）**：WebDAV 加密同步（design.md §8；含主密码 KDF、恢复码、事件流冲突合并）、AI 任务代理与页面理解（P1-2/P1-3）、统一工具层与本地 MCP Server、用户脚本、按站代理、站点数据策略、工作区隔离身份 UI。
  - 范围调整（2026-12-25）：用户脚本、按站代理原以「替代 Chrome 扩展」为由挂在此处，现放弃该理由，改按功能自身价值评估，可长期不做。
- **第三期**：阅读模式、剪藏、视频增强、深色模式；哨兵行动闭环、个人记忆、数据工坊、团队版（P1-4/P1-5）；WebMCP 客户端。翻译已并入页面深度理解（P1-3）。跨标签综合/组简报/标签管家降级为小功能（2026-12-25：标签间多无关、冷存不占资源，价值不成立为旗舰），有空再做、不进宣传主线。
- **明确不做**：Chrome 扩展兼容与扩展生态覆盖、自研引擎、VPN、深度下载管理器、同页子资源分流的本地转发代理、书签持续同步回流 Chrome；**冷存摘要/摘要索引与语义搜索**（原 P1-2/P1-3，2026-12-25 决定不做：关键词检索已够用，摘要与 embedding 的成本和正文外发代价不划算）。
