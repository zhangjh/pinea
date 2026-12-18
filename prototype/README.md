# 栖枝验证原型

目的：在投入正式开发前，验证设计方案中风险最高的几个点。
原型只做验证，不做产品功能；代码不进正式版。

> **安全警告**：本原型使用 `withGlobalTauri: true` 与 `csp: null`
> 以便快速验证，正式版绝对不能带这两项。

## 测量方法（先读，否则数据不可用）

- **macOS 进程归属**：WKWebView 的 WebContent/Networking 是 XPC
  服务，ppid 为 1，父进程链测不到。原型已改为父链 BFS + 进程名
  （WebContent/Networking/GPU）+ 启动时间窗口匹配；近似口径，
  同窗口启动的其他应用 WebKit 进程可能被计入。跑 V2 前先执行
  `ps -axo pid,ppid,rss,comm | grep -i webcontent` 确认归属方式；
  关键读数建议同时用 Activity Monitor 手工读三次取均值对照。
- **隐藏方式对照实验（温存验证前提）**：`hide()` 未必触发引擎
  节流。正式测温存前，用界面下拉依次试 hide() / 移出可视区 /
  1x1 三种方式，各观察隐藏标签 CPU 2 分钟，选能真正降下来的
  作为标准操作，并把结论记入验证记录。测不出增量时先怀疑
  测量方法，不要直接砍温存档。
- **采样频率**：内存/CPU 每 5 秒采样一次并自动记录，
  「导出测量 CSV」落盘复核；不要改回 1 秒，全量进程枚举
  本身会污染 CPU 测量。
- **已知问题**：webview `close()` 后 label 可能残留 stale entry，
  原型在重建前强制 close 同名 webview；若仍报 already exists，
  记录为 Tauri manager 行为并反馈。
- RSS 合计重复计入共享页，只看趋势；绝对指标 mac 用
  phys_footprint、Windows 用 Private Working Set（原型未实现，
  关键结论需手工对照）。

## 验证清单

| # | 验证点 | 方法 | 通过标准 |
|---|---|---|---|
| V1 | Tauri 多 WebView（unstable API）可用 | 一个窗口内创建多个子 WebView 并切换显隐 | 10 标签循环 50 次无崩溃、无残影 |
| V1b | IME 与交互完整性 | 双平台拼音输入、焦点切换、拖拽、右键菜单、缩放、全屏 | 候选窗定位与组合文本无异常，逐项可用 |
| V2 | 冷存真回收 | 打开 10 个重型页面 → 逐个销毁 → 看内存曲线 | 全部冷存后进程组内存回落至基线 +30% 内（mac 残留单列） |
| V3 | 冷恢复延迟 | 销毁后点击恢复，记录重载到可交互时间 | 点击到可交互 p50 < 1.5s（缓存命中） |
| V4 | 常用站点兼容 | 打开常用站点清单逐个检查 | 登录、视频、支付类页面可用 |
| V5 | Google OAuth 跳转 | 第三方站点「用 Google 登录」 | 识别拦截并能走系统浏览器跳转方案 |
| V6 | 广告拦截双平台 | （第二阶段）Win 请求拦截 / Mac WKContentRuleList | 规则生效且不误杀 |
| V7 | Bitwarden 桥接 | （第二阶段）CLI 查条目并注入填充 | 解锁会话与填充可靠 |

V1–V3 可在任一平台先跑；V2 必须在 Windows 与 macOS 各跑一遍
（macOS 已知冷存后残留 WebContent 进程，重点看残留量）。
V4–V5 需在主力机器上用真实账号站点验证。

## 运行

前置：Rust stable、Node（仅用于 Tauri CLI，可选）。

```bash
cd prototype
# 方式一：cargo 直接跑（无需 Tauri CLI）
cargo run --manifest-path src-tauri/Cargo.toml
# 方式二：Tauri CLI
npm i -D @tauri-apps/cli@^2 && npx tauri dev
```

Linux 需系统依赖：libwebkit2gtk-4.1-dev、libgtk-3-dev、
libsoup-3.0-dev、librsvg2-dev、libayatana-appindicator3-dev。
Windows 需 WebView2 Runtime（Win10 1803+/Win11 自带）；
macOS 需 Xcode Command Line Tools。

## 界面操作

- 左侧输入 URL 点「打开」，在右侧区域创建子 WebView 标签。
- 标签列表点「显示」切换（其余隐藏，模拟温存的隐藏限流前置动作）。
- 点「冷存」销毁该 WebView，只留 URL 描述符；点「恢复」重建。
- 顶部内存/CPU 读数每 5 秒刷新：本进程 + 子进程 RSS 合计（MB），
  用来观察打开/冷存前后的内存变化。注意 RSS 合计含共享页，
  只看趋势不看绝对值。
- 「一键打开测试组」打开 10 个常见重型站点；「全部冷存」逐个销毁。

## 记录结果

每项验证后把平台、数值、结论补到本文档下方「验证记录」，
并同步回 docs/design.md 的风险章节。

## 验证记录

（待填写）
