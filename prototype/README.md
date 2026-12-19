# 栖枝验证原型

目的：在投入正式开发前，验证设计方案中风险最高的几个点。
原型只做验证，不做产品功能；代码不进正式版。

> **安全警告**：本原型使用 `withGlobalTauri: true` 与 `csp: null`
> 以便快速验证，正式版绝对不能带这两项。

## 测量方法（先读，否则数据不可用）

- **macOS 进程归属**：WKWebView 的 WebContent/Networking 是 XPC
  服务，ppid 为 1，父进程链测不到。原型在启动时（尚无任何 webview）
  抓一次引擎进程 PID 作为基线，之后只统计「启动后才出现、且名字匹配
  WebContent / Networking / GPU / msedgewebview2 / WebKitWebProcess」
  的进程。**局限**：测试期间新启动的其他 WebKit 应用（Safari、其他
  Tauri 应用）也会被计入，跑 V2 前请关掉它们；PID 复用也会带来误计，
  读数异常时重启原型重采基线。关键读数同时用 Activity Monitor
  手工读三次取均值对照。
- **隐藏方式对照实验（温存 A 的前提）**：`hide()` 未必触发引擎
  节流。正式测之前，用界面下拉依次试 hide / 移出可视区 / 1x1，
  各观察隐藏标签 CPU 2 分钟，选能真正降下来的作为标准操作并记入
  验证记录。测不出增量时先怀疑测量方法，不要直接砍温存档。
  注意 1x1 会改变视口尺寸、触发页面重排甚至停掉视频，只作参考，
  不作为温存结论依据。
- **温存 B（冻结增量）本原型未覆盖**：`TrySuspendAsync` 尚未接线，
  仅 Windows 可测，与温存 A 分开记录。
- **采样频率**：内存/CPU 每 5 秒采样一次并自动累积，
  「导出测量 CSV」落盘复核；不要改回 1 秒，全量进程枚举本身会
  污染 CPU 测量。
- **webview 关闭语义**：`Webview::close()` 会**同步**从 Tauri manager
  移除条目（已核对源码，不存在 stale entry）；但引擎侧销毁是异步的，
  复用同一 label 立即重建会与原生 teardown 竞争。因此原型把
  **逻辑标签 ID 与原生 label 解耦**（恢复时用 `t1@r1`），正式版同样需要。
- RSS 合计重复计入共享页，只看趋势；绝对指标 mac 用 phys_footprint、
  Windows 用 Private Working Set（原型未实现，关键结论需手工对照）。

## 验证项

阈值与判据以 [docs/design.md](../docs/design.md) 第 18 节为唯一来源，
本文件只记录原型覆盖情况与操作方式，不重复维护阈值。

| 验证项 | 原型覆盖 | 操作 |
|---|---|---|
| 多 WebView 生命周期（V1） | 是 | 点「压测 10×50」（about:blank，测创建/销毁稳定性）；再用真实站点跑小循环看残影 |
| IME 与交互完整性（V1b） | 手动 | 打开中文站点，在页面输入框测拼音、候选窗定位、拖拽、右键、缩放、全屏 |
| 事件边界（外壳 UI vs 子 WebView） | 手动 | 页面聚焦时按 Ctrl+K / Ctrl+Tab；鼠标移入页面后看侧栏能否收起；从侧栏拖标签进页面区域 |
| 冷存回收（V2） | 是 | 「打开测试组(10)」→「全部冷存」→ 导出 CSV 看 total_mb 与 tabs_cold |
| 冷恢复延迟（V3） | 是 | 点「恢复」，日志给出点击到 load 的墙钟时间与页内 dcl/raf/load |
| 温存 A：隐藏节流 | 是 | 切换下拉三种隐藏方式，各跑一轮看 CPU 列 |
| 温存 B：冻结增量 | 否 | 需接 `TrySuspendAsync`，仅 Windows |
| 常用站点兼容（V4） | 手动 | 用真实账号逐站检查登录、视频、支付 |
| Google OAuth 跳转（V5） | 手动 | 第三方站点「用 Google 登录」 |
| 广告拦截（V6） | 未覆盖 | 第二阶段 |
| Bitwarden 桥接（V7） | 未覆盖 | 第二阶段 |
| 按站代理 profile（V8） | 未覆盖 | 需 `profile_identifier` + `proxy_url` + 独立 data directory |

## 运行

前置：Rust stable、Node（仅用于 Tauri CLI，可选）。

```bash
cd prototype
# 方式一：cargo 直接跑（无需 Tauri CLI）
cargo run --manifest-path src-tauri/Cargo.toml
# 方式二：Tauri CLI
npm i -D @tauri-apps/cli@^2 && npx tauri dev
```

`tauri` 已按精确版本锁定（`=2.13.1`）：多 webview 属于 `unstable`
API，小版本间可能变动，不要放开成范围版本。

Linux 需系统依赖：libwebkit2gtk-4.1-dev、libgtk-3-dev、
libsoup-3.0-dev、librsvg2-dev、libayatana-appindicator3-dev。
Windows 需 WebView2 Runtime（Win10 1803+/Win11 自带）；
macOS 需 Xcode Command Line Tools。

## 界面操作

- 左侧输入 URL 点「打开」，在右侧区域创建子 WebView 标签。
- 标签列表显示「逻辑 ID → 原生 label」，恢复后会换成新 label。
- 点「显示」切换（其余按当前隐藏方式处理，对应温存的隐藏限流前置动作）。
- 点「冷存」销毁 WebView，只留 URL 描述符；点「恢复」重建并等待 load。
- 顶部内存/CPU 读数每 5 秒刷新：本进程 + 引擎进程 RSS 合计。
- 「压测 10×50」：50 轮，每轮创建 10 个空白标签再全部销毁，输出失败次数。
- 「导出测量 CSV」：time, tabs_alive, tabs_cold, total_mb, children_mb,
  child_count, cpu_percent。

## 记录结果

每项验证后把平台、数值、结论补到本文档下方「验证记录」，
并同步回 docs/design.md 第 18 节。

## 验证记录

### 2026-12-19 Linux 沙箱自测（Xvfb + WebKitGTK，debug 构建）

`QIZHI_SELFTEST=1` 无头自测：10 个重型 data: 页（各约 20 万对象 +
2000 节点 DOM）× 5 轮创建/冷存，failures=0。

| 阶段 | total_mb | child_count |
|---|---|---|
| 基线（仅外壳） | 348.9 | 2 |
| 10 标签打开 | 2205.1 | 12 |
| 全部冷存（5 轮） | 353.8–354.8 | 2 |
| 冷恢复（data: 页） | 墙钟 258ms，页内 load 13ms | — |

结论（仅 Linux/WebKitGTK 口径）：多 WebView 生命周期稳定；
冷存净回收率约 99.7%（增量口径），5 轮无泄漏累积；
每重型标签约 185MB RSS（含共享页重复计入）。
**不代表 Windows/macOS**：WebView2 进程共享与 mac XPC 残留
仍须真机验证。

隐藏方式 CPU 对照已修正测量方法后复跑（2026-12-19 第二轮）：
重型页加入周期性 timer/rAF 工作（静态页在任何隐藏方式下都
约 0 CPU，对照无意义）；每种方式 settle 6 秒、丢弃首个
sysinfo 读数（其 CPU% 跨整个 settle 窗口、含切换瞬间），
再取 3 个 2 秒间隔样本平均。Linux 结果 hide 1.9% /
offscreen 1.4% / tiny 1.2%，三者都低、无法区分——Xvfb 下
窗口非活跃，连可见标签也被节流，Linux 口径不作结论；
该对照的判定留给 Windows/macOS 真机（窗口活跃时跑）。
冷存 5 轮仍稳定回落至约 355MB，failures=0。

自测中发现并已修复的测量 bug：sysinfo 在 Linux 把线程列为
进程且每线程报全量 RSS，不过滤会把内存放大到线程数倍
（曾测出基线 5.4GB）；data: URL 需 `webview-data-url` feature。

### 2026-12-19 macOS 真机自测（用户机器，debug 构建）

| 阶段 | total_mb | child_count | CPU |
|---|---|---|---|
| 基线（仅外壳） | 195.4 | 3 | 0.0 |
| 10 标签打开 | 909.4 | 13 | 31.1 |
| hide 隐藏 | 910.9 | 13 | cpu_avg 3.6 |
| offscreen 隐藏 | 883.8 | 13 | cpu_avg 11.8 |
| tiny 隐藏 | 873.2 | 14 | cpu_avg 10.9 |
| round0–2 全部冷存 | 938 → 1516 → 1563 | 15/13/13 | — |
| round3–4 全部冷存 | 393 → 379 | 5/4 | — |
| 冷恢复（data: 页） | 墙钟 291ms，页内 load 4ms | — | — |

判读（对照 design 第 18 节阈值）：

- **温存 A 成立，且标准操作是 hide()**：cpu_avg 3.6%，明显低于
  offscreen 11.8% / tiny 10.9%。引擎响应视图隐藏并节流；
  移出可视区与 1x1 反而不触发。温存档保留，隐藏方式定 hide()。
- **冷存回收最终达标，但回收是延迟的**：前三轮冷存后内存不降
  反升（WebContent 进程池保留/复用，child_count 维持 13–15），
  第四轮才回落到 379MB。按最终值算：增量峰值 714MB，残留增量
  183MB，净回收率 74.4%（阈值 ≥70%，勉强过）；残留约 18MB/标签
  （阈值 ≤45MB，过）。**产品含义**：冷存后内存不会立即归还，
  预算面板会看到「已冷存但内存未降」的滞后；GC 触发逻辑不能
  假设销毁即回收，需按进程池实际占用做预算。
- 每重型标签增量约 71MB（mac，RSS 口径含共享页）。
- 出现一条 IMK mach port 错误日志（输入法相关），IME 专项
  验证（V1b）时需复现确认是否影响中文输入。
- failures=0，多 WebView 生命周期在 mac 成立。

### 2026-12-19 Windows 虚拟机自测（mac 下 Windows VM，debug 构建）

口径：虚拟机 + ARM 版 Windows，CPU 绝对值失真，只看相对排序；
进程模型与回收行为为真实 WebView2。

| 阶段 | total_mb | child_count | CPU |
|---|---|---|---|
| 基线（仅外壳） | 334.0 | 6 | 11.7 |
| 10 标签打开 | 1349.4 | 16 | 16.7 |
| hide 隐藏 | 1337.0 | 16 | cpu_avg 6.4 |
| offscreen 隐藏 | 1317.4 | 16 | cpu_avg 16.2 |
| tiny 隐藏 | 1219.7 | 16 | cpu_avg 17.9 |
| 全部冷存（5 轮） | 361–371 | 6 | — |
| 冷恢复（data: 页） | 墙钟 654ms，页内 load 64ms | — | — |

判读：

- **温存 A 双平台一致**：hide cpu_avg 6.4%，明显低于
  offscreen 16.2% / tiny 17.9%，与 mac 排序相同。hide() 为
  双平台标准隐藏操作，温存档定版。
- **冷存回收 Windows 立即且干净**：第一轮冷存即回落到 369MB，
  与 mac 的延迟回收形成对比。净回收率 96.5%（增量 1015MB →
  残留 32MB），残留约 3.2MB/标签，5 轮稳定无累积。
  WebView2 销毁 webview 后 renderer 进程确实退出。
- 每重型标签增量约 102MB（Windows VM，RSS 口径）。
- 基线子进程 6 个（WebView2 browser/GPU/utility 等共享进程），
  基线内存 334MB 高于 mac 的 195MB。
- failures=0。V1（多 WebView 生命周期）、V2（冷存回收）、
  温存 A 三项双平台验证通过；剩余未测：IME 专项、事件边界、
  温存 B（TrySuspendAsync，仅 Windows）、V4–V8。
