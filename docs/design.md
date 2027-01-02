# 松针 Pinea 设计方案

> 版本：v4（2026-12-18，第三轮审阅修订：第一期排期矛盾、MCP Origin 规则、
> 代理作用域更正、事件边界验证项；核对 tauri 2.13.1 / wry 0.58.2 源码）
> v4.1（2026-12-23：桌面壳由 Tauri 2 迁移为 tao 0.38 + wry 0.58 + muda 0.22
> 自建薄壳，见 §3 与 docs/migration-wry.md）
> v4.2（2026-12-23：第三方 Cookie 恢复引擎默认跟踪防护；带尺寸 OAuth/SSO
> 弹窗改由松针自建 webview，见 §6）
> v4.3（2026-12-23：带尺寸弹窗与标签共用同一套指纹处理（Windows Client
> Hints 去 WebView2 品牌、macOS 桌面 Safari UA），关闭走 `pinea-bridge://popup-close`）
> v4.4（2026-12-25：AI 场景定版为原生浏览器自动任务优先，标签中心型 AI
> 降级；付费模式定版方向为订阅为主、买断为辅，见 §9.3/§9.5）
> 口号：收放有度，针针有数。
> 本文档记录已拍板的决策；标注「起始建议」的参数待原型实测后调校。

## 1. 立项背景与定位

Chrome 资源占用过高：每个子系统都按「内存够用」设计，只给模糊档位，
占用随标签数无界增长且漂移大。松针的定位不是又一个 Chromium 换皮，
而是重新实现浏览器**产品层**：外壳 UI、标签管理、资源策略、数据层、
内置模块与 AI 层。引擎层全部使用现成库与系统 WebView，不自研。

核心差异化三样：

1. **可控预算**：已加载标签数有硬上限，内存占用可见、可归账、尽力回收。
   不承诺内存确定性——进程管理权在 WebView 运行时，不在松针（见 4.3）。
2. **模块条件激活**：同类功能模块按三档配置加载，不常驻吃资源。
3. **AI 原生层**：松针本身就是浏览器，AI agent 原生住在里面替用户
   在网页上干活——完整页面感知、真实登录态、多标签并行受资源预算
   护航、人机接力无割裂；外部 AI 工具靠插件/CDP 桥接控制浏览器，
   脆弱、慢、权限受限，这是结构性差距。浏览器能力同时以工具层形式
   对外部 Agent（MCP）开放。AI 接入双通道：BYOK 自带 Key，或订阅
   内含额度免配置（见 §9.5）。

## 2. 已定版决策总表

| 事项 | 决策 |
|---|---|
| 引擎 | tao 0.38 + wry 0.58 + muda 0.22 自建薄壳 + 系统 WebView（Win WebView2 / Mac WKWebView） |
| 平台 | 目标 Windows + macOS 同一套方案；实施先单平台跑通再扩（见第 12 节） |
| Chrome 扩展兼容 | 放弃；不承诺覆盖扩展生态，同类能力按自身价值决定是否内置。扩展场景由后续内置 AI 智能功能按需补齐，不做常驻 AI 扩展 / 扩展宿主（2026-12-28 定版，见 §15） |
| 标签管理 | 垂直侧栏 + 两级标签树（工作区 → 标签组 → 标签节点） |
| 资源治理 | 分级 GC（两档或三档由温存实测决定）+ 标签数硬上限 + 预算面板与归账 |
| 同步 | WebDAV（用户自备存储）+ 客户端 E2E 加密、自研同步引擎；官方中继服务器为付费备选、暂不实现（2026-12-27 定版，见 §8） |
| 密码 | 内置加密保险库为主路径（数据本地加密存储、密钥由系统钥匙串托管、主密码恢复；密码密文随 WebDAV 加密同步跨设备、同步免费，2026-12-27 修订）；Bitwarden/1Password 只做导入（桥接 2026-12-27 砍掉，内置保险库够用；见 §7.4） |
| AI | 原生自动任务 agent 为主打（§9.3）；BYOK + 订阅额度双通道；统一工具层 + 本地 MCP Server + WebMCP 客户端 |
| 付费模式 | 订阅为主、买断为辅、团队版后置（§9.5）；免费版给足资源治理核心承诺，不锁定位卖点 |
| 无痕模式 | 单一无痕工作区（单会话、运行时标签不落盘），不做独立窗口/单标签混排 |

被否决的路线及原因：

- **自研引擎**：Web 平台整体（DOM/CSS/JS/Web API/沙箱/兼容性怪癖）
  是团队级工程，个人项目不可行。
- **Chromium 分叉 / 统一 CEF**：自带引擎意味着自跟安全更新节奏、
  编解码与 DRM 自理；放弃扩展兼容后其唯一优势消失。
- **Electron**：自带 Chromium 且只支持扩展 API 子集，两头不占。
- **WebView2 单独 / 混合路线**：WebView2 无 macOS 版，违反双平台同方案。

## 3. 引擎层

- 一套 Rust 核心 + 一套 Web UI 外壳；不自带引擎，安装包小。
- 引擎安全更新由微软/苹果随系统推送；编解码与 DRM 用系统现成的。
- 代价（明示）：「一套代码、两个引擎」——Windows 是 Chromium 行为，
  macOS 是 Safari 行为，站点兼容需双平台回归。
- 桌面壳是自建薄壳，不是 Tauri：tao 0.38 负责窗口与事件循环，wry 0.58
  负责 webview（系统 WebView），muda 0.22 负责原生菜单；不内置 Chromium，
  不 vendor 任何框架源码。Tauri 方案被否决的原因是它无条件向所有 webview
  注入运行时（`__TAURI_INTERNALS__` / `isTauri`），且多 webview 仍在
  `unstable` 特性后。
- 线程模型：tao `Window` 与 wry `WebView` 只在主线程创建、操作和 drop；
  worker 线程通过 `Shell` 句柄把闭包投递回事件循环，阻塞型 DB 逻辑不进
  主线程。
- 引擎层零注入（硬约束）：只有外壳 webview（`pinea://` 资产 +
  `window.__PINEA__` IPC，保持 `invoke` 与 `listen` 回调的 `{ payload }`
  形状）挂 IPC handler；远程标签 webview 不挂 IPC，页面没有
  `window.ipc`、`__TAURI__`、`__TAURI_INTERNALS__`、`isTauri`、
  `__PINEA__`，仅注入松针自有功能脚本（PROBE / PERM / BRIDGE / KEYS，
  以及普通 window.open 标签的 `window.close` shim）。带尺寸的 OAuth/SSO
  弹窗是松针自建的独立窗口 + 弹窗 webview（见 §6 弹窗），不挂 IPC，
  不进入标签列表。页面必须按普通 Web 应用渲染。
- 页面 → 外壳桥接（`pinea-bridge://`）：注入脚本把信号编码成
  `pinea-bridge://…` URL 用 `window.open(url, '_blank')` 发出，外壳在
  new-window 回调（WebView2 `NewWindowRequested` / macOS WKUIDelegate）里
  识别、交 Rust 处理并 `Deny`（不建窗口、页面不触发 `beforeunload`、不抢
  输入焦点）。右击菜单、权限/定位询问、快捷键、保险库信号与弹窗
  `window.close` shim 共用这条通道。`on_navigation` 保留同一路由作为兜底：
  Linux WebKitGTK 默认拦截非用户手势的 `window.open`，页面脚本按
  `navigator.userAgent` 含 Linux 时退回顶层导航。不用取消顶层导航的方式：
  WebView2 里取消导航仍会触发 `beforeunload` 并失焦，导致 SSO 登录页
  输入丢字、神策 `$WebStay` 刷屏、提交被干扰；新通道零 `beforeunload` /
  零失焦（Windows 实机 E2E 已验证）。
- 数据目录保持不变：应用数据 `%APPDATA%\cn.zhangjh.pinea`（pinea.db）、
  WebView2 profile `%LOCALAPPDATA%\cn.zhangjh.pinea\EBWebView`；macOS
  `~/Library/Application Support/cn.zhangjh.pinea`，升级不丢历史、会话与
  标签登录态。
- 平台差异：快捷键 Windows 用 `browserAcceleratorKeys=false` + 页面
  KEYS_JS 桥接（经 `pinea-bridge://key` 转发），macOS 用原生 NSEvent
  监听；缩放 Windows 走 WebView2 `SetZoomFactor`，macOS 走 WKWebView
  `pageZoom`（macOS 11+）。
- 打包链路（2026-12-28/29 更新）：CI release 工作流三平台构建并上传到
  `zhangjh/pinea-site` Releases——Windows 为裸 `pinea.exe`（未签名）、
  macOS 为 `Pinea.app` 打包的 `.dmg`（`scripts/package-macos.mjs`，优先用
  固定本地证书 `Pinea Local Signing` 签名、缺失时退回 ad-hoc，**不公证**）、
  Linux 为 `.tar.gz`；无 NSIS 安装器。签名口径见 §17。
- macOS WKWebView 温存冻结能力弱、冷存后残留 WebContent 进程
  无法主动杀（前期引用数字约 17% / 39MB，无测量条件记录，
  不作为决策依据；以原型 V2 按第 18 节口径复现后为准）。
  mac 上 GC 更激进地直接冷存，跳过或缩短温存档。
- Google OAuth 嵌入式 WebView 会被拦截（`disallowed_useragent`，
  WKWebView 在拦截名单）；此类登录走系统浏览器跳转。

## 4. 资源治理：标签 GC 与可控预算

标签保持打开、标签栏保留；闲置后释放页面资源但不关闭，
点击时重新加载。借鉴 GC：有回收、有 Roots、有预算。

### 4.1 三级状态（参数已于 Mac / Windows 真机基准实测，见 `docs/resource-bench-report.md`）

- **Live（活跃）**：当前与最近使用的标签完整保留；切走后隐藏限流。
- **Warm（温存）**：隐藏约 3 分钟后冻结，暂停定时器与动画，
  CPU 接近零，页面状态保留。Windows 用 WebView2 `TrySuspendAsync`；
  macOS 温存弱，缩短或跳过此档。
- **Cold（冷存）**：隐藏约 15 分钟或超出预算后销毁 WebView，
  只保留描述符：URL、标题、图标、缩放、缩略图，
  以及尽力保存的滚动位置与自维护的 URL 访问序列。
  点击时重载，先显示缩略图/骨架屏。
  注意：引擎无导出 history 的公开 API，前进后退栈只能用自维护
  URL 序列近似重建（重建会触发加载）；POST 结果页、表单提交后
  页面、SPA 内部路由状态冷恢复后丢失。统一口径：尽力恢复，不保证。

### 4.2 回收触发与 Roots

- 触发叠加：闲置时长、已加载标签数/总内存预算超限、
  系统内存压力、电量状态。
- GC Roots（永不自动回收）：当前标签、固定标签、播放音视频中、
  会议/摄像头/麦克风占用、下载中、有未提交输入、支付流程中、
  用户白名单站点。
- 回收分数综合：闲置时长、内存占用、重载成本、回访概率、
  状态丢失风险。刚恢复的标签保护约 10 分钟防反复回收；
  常回访站点自动延长存活。
- 回收前保存：滚动位置、非敏感表单、缩略图；检测未保存输入与
  `beforeunload`。
- 悬停约 300ms 预加载、键盘切换预加载相邻标签，降低冷恢复体感延迟。
- AI 不进 GC 关键路径，确定性规则优先（回收评分 / 回访加权均为确定性
  规则）。

### 4.3 硬预算与资源面板

- 硬上限只覆盖可测、可控项：已加载标签数 ≤7（起始建议）、
  模块激活数、缓存配额 1GB。内存预算（系统内存 25%、上限 3GB）
  是软目标与回收触发线，不是承诺值。
- 原因：WebView2 同一数据目录内 browser/GPU/utility 进程共享，
  renderer 按站点隔离而非按标签，无按标签杀进程的 API；
  macOS 冷存后残留 WebContent 进程无法主动杀。按标签精确记账
  做不到，资源面板按进程组归账并标注估算成分。
- 资源面板：标签进程组、模块、GPU、缓存、后台任务各占多少；
  回收后验证内存真的降下来，而不只看标签进程。
- 每站点资源档案：记录哪个站最吃内存，GC 策略按站学习。
- 预期收益须对竞品基线论证（见第 14 节），不对 Chrome 默认值：
  Chrome Memory Saver、Edge Sleeping Tabs、Arc/Zen 已有冻结与
  回收。松针的净增量是标签数硬上限、归账透明度、更短的回收
  周期与 AI 层，不是「省 60–75%」这类对默认值的数字。
- 温存档目标单一化为 CPU/电量：引擎在标签隐藏时本就会节流
  定时器/动画，温存的增量收益须在原型里用隐藏标签 CPU 基线
  对照组测出，测不出增量就砍掉温存档、只留活跃/冷存两级。

## 5. 标签管理：垂直侧栏与两级标签树

### 5.1 布局

垂直侧栏 + 顶部只留地址栏。侧栏收起后完全隐藏、网页占满窗口，
展开/收起走快捷键或顶栏按钮；收起态由顶栏胶囊接管标签切换、新建与关闭。
横向标签栏在 20 个标签以上标题即不可读；垂直列表标题完整、
可滚动，宽屏横向空间富余，顶部还给内容。

侧栏三区，对应 GC 状态：

- **固定区**：常驻站点图标网格，永不回收，独立于树外。
- **活跃区**：当前工作区的标签，完整标题，状态点区分活跃/温存。
- **冷存区**：已回收标签按时间分组（今天/昨天/更早），变淡显示，
  悬停显示标题/域名与最后访问时间。

标签栏本身即资源面板：多少活着、多少冷存、占多少内存，一眼可见。

### 5.2 两级标签树（归档组内可带书签目录）

```text
工作区（第一级，如：工作 / 研究 / 生活）
└─ 标签组（第二级，如：浏览器选型 / 默认分组 / 已归档）
   ├─ 标签节点（叶子，带状态：活跃/温存/冷存/归档）
   └─ 书签目录节点（仅归档组，kind='folder'，可多级折叠）
      └─ 标签节点（归档书签）
```

- **标签是持久节点，状态只是属性。** 节点有唯一 ID，状态在
  活跃/温存/冷存/归档之间流转，位置在树里不动。已保留节点的
  关闭即归档，不等于删除；未保留的普通标签关闭后只进历史表
  （见下条），不进树。书签是节点上的「收藏」标记（`retained`，`⌘D` 一键切换，关闭后归档保留）；
  目录书是归档组内只做归类与折叠的容器节点，不参与加载、GC 与会话恢复。
- **历史不进树。** 历史量级是万到十万级，全部变树节点会撑爆
  UI 与归类。数据分层：历史表（不进树，只供关键词搜索）+
  用户显式保留、固定或常访问的页面才升格为树节点。
  关闭标签时默认只进历史表；在树中显式保留过的节点关闭后
  转归档状态留在树里。
- **自动成树，手动整理。** 新标签默认挂在来源页面下（组内缩进
  显示来源关系，不增加目录层级）；拖拽可移动到任意组。
  新标签先进默认分组，AI 定期建议归类，用户一键确认。
- 默认分组、收藏与已归档是每个工作区的内置组；Ctrl+D 收藏与一次性导入的
  Chrome 书签都进入「收藏」。打开收藏会把它变回默认分组的活动标签，
  关闭时再自动归档回收藏，收藏组只承载「保存的书签」。
- **目录节点带统计**：子标签数、活跃数、总内存占用。
  对组可整组冷存、整组归档、整组导出 Markdown、存为会话快照。
- **去重**：去重键为工作区 + 隔离身份 + 规范化 URL；同键重复
  打开定位到已有节点并更新访问时间。不同隔离身份的同 URL
  是不同节点；保留「强制新建」入口（对比阅读、同页不同锚点）。
- 冷存超过 7 天（起始建议）自动移入归档组（收藏节点回收藏）；归档可搜索恢复。
- 约束：标签层级不超过两级（收藏组内的书签目录节点除外，可多级嵌套、
  只做归类与折叠）、默认分组定期清空、AI 归类兜底。
  做到则树是资产，做不到则树是垃圾场。

### 5.3 找标签靠搜索

- `Ctrl+K` 快速查找直接复用地址栏输入框（清空并聚焦）：搜索、跳转、
  找标签、执行命令（`@ai` 提问随 P1 AI 接入）；不再单设命令面板浮层。
  检索为关键词匹配，覆盖全部标签（含冷存）、历史、书签；结果显示节点在树中的路径。
- `Ctrl+Tab` 最近使用切换，带缩略图预览。
- 总览网格：全部标签缩略图平铺，视觉定位。

## 6. 基础浏览

按 Chrome 习惯默认实现：前进后退刷新、页内查找、缩放、打印与 PDF
（内置看 PDF）、右键菜单、标准快捷键、会话恢复、崩溃后恢复标签树、
从 Chrome 导入书签与历史。

已拍板的具体策略：

- **身份隔离**（规划项，当前薄壳未实现）：工作区默认共享登录态，可对
  单个工作区开启隔离（独立 Cookie/存储）。落到 wry 上是 macOS 14+ 每个
  隔离工作区一个独立 `WKWebsiteDataStore`，Windows 用 WebView2
  `CoreWebView2ControllerOptions.ProfileName`（同一 data directory 内
  共享一个浏览器进程）。`Cargo.toml` 依赖按精确版本约束，不用宽松范围。
- **权限默认**：通知默认拒绝；摄像头/麦克风/定位默认询问；
  第三方 Cookie 按各平台引擎默认的跟踪防护处理（不全局拦截，见下）。
  实现（M1，macOS 实机验证）：
  - 通知由初始化脚本重写 `window.Notification`：`permission` 恒为
    `denied`，`requestPermission()` 返回 `denied`，构造抛
    `TypeError`；其他未知权限种类在原生回调一律拒绝。
  - 桥接消息里的 origin 仅作声明，不信任：外壳按当前主框架 WebView
    URL 计算真实 origin，与声明不一致直接拒绝（防止跨源伪造授权或
    骗取定位）。
  - 摄像头/麦克风/定位由初始化脚本拦截 `getUserMedia` 与
    `navigator.geolocation`，经 `pinea-bridge://perm` 桥接消息请
    外壳弹窗；决定写入 `site_permissions(origin, kind, decision,
    updated_at)`，按 origin 记住。授权仅当前文档有效
    （`perm_grants` 按标签 label 记录，主框架提交新文档即清）。
    子框架（iframe）不发权限请求、一律立即拒绝，避免跨域 iframe
    继承顶层授权。
  - 包装必须打在原型（`MediaDevices.prototype.getUserMedia`、
    `Geolocation.prototype.*`）而非实例上：WebKit 在 JS 包装对象被
    GC 后重新访问 `navigator.mediaDevices` 会得到新的原生包装对象，
    实例级补丁会静默丢失（表现为摄像头先请求能过、麦克风后请求就
    绕过询问直接 `NotAllowedError`）。原型级补丁实测跨 GC 持续生效。
  - macOS 在 `WKWebViewConfiguration` 上设私有
    `_mediaCaptureEnabled = YES` 才启用 `getUserMedia`（否则
    WebKit 直接 `NotAllowedError`，不回调）；原生
    `on_permission_request` 仅在当前文档有对应 grant 时 `Allow`，
    其余 `Deny`，系统级摄像头/麦克风授权仍由 macOS TCC 决定。
  - macOS 无 WebKit 定位权限 API：外壳放行后经
    `pinea-bridge://geo` 调 CoreLocation 取坐标回填页面；系统未
    授权/拒绝、不可用、超时分别映射为 geolocation code 1/2/3。
  - 第三方 Cookie（2026-12-23 修订：不再全局拦截）：
    - 结论：Windows 与 macOS 都保持各自引擎默认的跟踪防护，不额外
      全局封禁第三方 Cookie。与 Chrome/Edge 默认（允许第三方 Cookie +
      跟踪防护）一致，避免把功能性第三方 Cookie（登录/校验 iframe）一起
      拦死。
    - 历史：Windows 曾在主窗口与子 webview 统一追加 Chromium 测试参数
      `--test-third-party-cookie-phaseout`，把全部第三方 Cookie 拦掉
      （2026-12-21 实测跨站 iframe 内 `document.cookie` 为空、一阶
      Cookie 正常）。2026-12-23 实测该参数导致 x.com 登录失败，控制台报
      `Third-party cookie blocked in Microsoft Edge due to Microsoft Edge
      flags or browser settings`；已移除该参数，回到 wry 默认参数
      （即仅保留 `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`）。
      2026-12-23 复测：跨站 iframe 内 `document.cookie` 可写可读
      （`tp=1`），一阶 Cookie 正常。
    - Windows 保留 WebView2 默认跟踪防护（`EnableTrackingPrevention`
      默认开启，级别 BALANCED：拦截已知跟踪器，放行功能性第三方
      Cookie）。不要再用 `--test-third-party-cookie-phaseout` 这类
      全量封禁的测试开关。
    - macOS：WKWebView 默认 ITP（实测第三方 iframe 的 `document.cookie`
      为空、同源带凭据 fetch 不带 Cookie；一阶 Cookie 正常），不调用
      创建后会抛异常的私有 `_setShouldRelaxThirdPartyCookieBlocking:`。
      x.com 登录在 macOS 上是否受 ITP 影响**未做真机验证**，若复现
      同样问题再单独评估按站点放开。
  - User-Agent（2026-12-23 修订）：
    - Windows 标签 webview 不覆盖 UA，使用 WebView2 原生 UA（桌面 Edge
      形态，版本号随运行时）。原因：Chromium 的 Client Hints
      （`Sec-CH-UA`、`navigator.userAgentData`）由运行时生成，不受
      `with_user_agent` 影响；若只伪造 UA 字符串，会得到「UA 说旧版
      Chrome/131，Client Hints 说运行时版本 159」的自相矛盾指纹，
      风控/反自动化系统（2026-12-23 实测 x.com 新登录流程）会判定为
      伪装并拒绝登录。保持原生 UA 可让 UA 与 Client Hints 版本一致。
    - Windows 同时经 CDP `Emulation.setUserAgentOverride` 去掉 WebView2
      在 Client Hints 里额外附加的 `"Microsoft Edge WebView2"` 品牌（普通
      Edge 不发送该 token；它把请求标记为嵌入式 WebView，是反自动化评分
      与 Google 嵌入式 WebView OAuth 拦截的识别点）。流程：外壳 webview
      （`http://pinea.localhost`，安全上下文）启动时用
      `navigator.userAgentData.getHighEntropyValues` 读取运行时原生 UA /
      Client Hints 元数据，经 IPC `report_ua_hints` 报给 Rust
      （`webview::ua_hints`）；标签 webview 先以空白文档创建，再用该元数据
      覆盖并仅剔除 `Microsoft Edge WebView2` 品牌，CDP 回调确认生效后才
      Navigate 首个 URL——主文档请求即为干净指纹。除该 brand token 外，
      UA 字符串、版本号、platform / platformVersion / architecture /
      bitness / model / wow64 全部取引擎运行时原值，不自造常量、不随运行时
      升级过期；属原生引擎改写（请求头与 `navigator.userAgentData` 由浏览器
      计算），不向页面注入脚本。未收到报告或 CDP 调用失败时回退原生 hints。
      带尺寸的 `window.open`（OAuth/SSO 弹窗）同样适用：弹窗由松针自建
      webview（`NewWindowResponse::Create`，见 §6 弹窗），在交还 WebView2
      之前同步等待覆盖完成，弹窗首个请求（OAuth URL 本身）即不带 WebView2
      品牌；成功上报前或覆盖超时则降级为引擎原生 hints（不阻塞弹窗）。
    - macOS（WKWebView，无 Client Hints）与 Linux 仍覆盖为桌面
      Safari / Chrome UA，避免站点按裸 WebKit 内核降级或强跳 HTTP。
      macOS 弹窗同样由松针自建（`Create`，共享 opener 的 configuration），
      并设置同一桌面 Safari UA；Linux 无 Client Hints，弹窗保留引擎原生
      `Allow`。
  - 标签 URL、历史与授权清除只在主框架提交
    （`on_page_load` Started 的 `payload.url()`）更新：
    WKWebView 的导航策略回调会被 iframe 触发，写在
    `on_navigation` 会把 iframe URL 写进标签并误清授权。
  - 系统依赖：`src/Info.plist` 声明摄像头/麦克风/定位
    三项 UsageDescription（打包后的应用包需带同一份）。
  - Windows：定位在用户同意后直接调用 WebView2 原生
    `navigator.geolocation`（依赖系统定位服务；权限仍由外壳按 origin
    询问并记录），2026-12-21 在 Windows 实机验证弹窗与取点通过；
    摄像头/麦克风走同一条 `PermissionRequested` 授权链路。
- **下载**：默认保存到系统下载目录下的 `Pinea` 子目录，设置 → 下载可
  指定目录（设备本地设置，不随同步走），也可开启「每次下载前询问保存
  位置」逐次另存为（取消对话框即取消下载）。下载中在下载面板与侧栏提示
  实时显示已下载大小与速率（轮询目标文件大小，完成后自动收起）；完成
  通知带「打开文件 /
  打开所在文件夹」动作，下载面板同样可打开/定位；不自动打开。
  macOS 下载中 / 进度提示可暂停、继续、停止：暂停用 `WKDownload.cancel:`
  取回 resume data（修正其中内嵌的 Range 起点，避免二次续传偏移重复累加），
  继续用 `resumeDownloadFromResumeData:` 续传（服务端不支持 Range 时从头
  重下）；停止丢弃 resume data 并删除未完成文件，记录状态置为已停止
  （应用重启后遗留的暂停记录同样标记为已停止）。暂停后的记录与内存句柄
  绑定，不能跨重启恢复。Windows 暂不支持暂停/继续/停止。高风险
  类型只做提示、
  不拦截（把判断权留给用户）：
  - 高度提示（toast + 下载面板标记）：最后一级扩展名为可执行/安装包/
    脚本（exe、msi、bat、cmd、ps1、vbs、js、jar、dmg、pkg、sh 等），
    双扩展名伪装（如 `invoice.pdf.exe`）合并提示；
  - 轻提示（仅下载面板标记）：启用宏的 Office 文档（docm/xlsm/pptm）、
    明文 HTTP 下载。
  - 判定只依据文件名与 URL，不检查文件内容。
- **弹窗**：带尺寸的 `window.open(url, name, "width=...,height=...")`
  （Google Identity Services、Apple/Microsoft 登录、支付确认等）由松针
  自建弹窗：独立 tao 窗口 + 该窗口内的弹窗 webview，通过 wry
  `NewWindowResponse::Create` 把 webview 交还引擎——引擎仍把它绑定为
  opener 的子 webview，`window.opener`、`postMessage` 与 COOP 语义与原生
  弹窗一致（若并进普通标签，opener 关系丢失，GSI 报
  `Failed to open popup window ... Maybe blocked by the browser?`、回调页
  白屏）。之所以自建：只有自己持有的 webview 才能套用与标签相同的指纹
  设置（Windows 在交还前同步完成 CDP Client Hints 覆盖，去掉 WebView2
  品牌；macOS 设桌面 Safari UA）。弹窗窗口按 features 尺寸/位置创建
  （缺省居中 520×640），随页面标题更新标题栏，不进入标签列表、不持久化。
  关闭路径：页面 `window.close()` 经注入的弹窗 close shim 走
  `pinea-bridge://popup-close`（每弹窗独立 token 校验）→ 主线程先 drop
  webview 再 drop 窗口；用户关窗走 tao `WindowEvent::CloseRequested`
  （按 `WindowId` 区分主窗口与弹窗，只关弹窗不退出应用）；主窗口退出时
  统一关闭全部弹窗。弹窗内无尺寸的 `window.open` / `target=_blank` 仍按
  新标签打开。Linux 无 Client Hints，保留引擎原生 `Allow`。
  2026-12-23 Windows 实测：本地夹具带尺寸弹窗首个请求 `sec-ch-ua` 仅
  Chromium / Not/A)Brand / Microsoft Edge 三个品牌、`navigator.userAgentData`
  与 UA 版本一致（159）、`window.opener` 存在、双向 `postMessage` 到达、
  2.5s 后 `window.close()` 自关且主窗口存活；`WM_CLOSE` 关闭常驻弹窗后
  弹窗 target 消失、主窗口与标签不受影响。macOS 路径与标签共用窗口/webview
  构造代码，**未做真机验证**（注意：macOS 共享 opener 的
  `WKUserContentController`，wry 会跳过弹窗自身的初始化脚本，弹窗
  `window.close()` 自关依赖 WebKit 默认行为，未实测）。
- **快捷键**：一套 action id 同时供菜单与键盘使用，全部汇入
  `handle_menu`。macOS 走 `shortcuts.rs` 的 NSEvent 本地监听（在
  webview 之前截获）；Windows/Linux 下 WebView2 获得焦点时菜单加速键
  不进消息循环，故主窗口设 `browserAcceleratorKeys=false`，改由共享表
  `src/ui/shortcuts.js` 在捕获阶段匹配：外壳 UI 直接执行本地动作，子
  webview 则经 `pinea-bridge://key` 转发（每个 webview 注入独立的
  token，页面脚本无法伪造），只认 `isTrusted` 的真实按键。
  2026-12-21 Windows 实机验证：F11/Ctrl+Shift+F 全屏、Ctrl+F 查找、
  Ctrl+B 侧栏、Ctrl+T 新建、Ctrl+D 收藏均触发。
- **外部衔接**：外部协议链接（mailto、会议软件唤起）逐个确认；
  是否设为系统默认浏览器由用户决定。
- **默认浏览器**：设置页「默认浏览器」卡片（IPC `default_browser_status` /
  `set_default_browser`），三平台都做。**系统浏览器身份来自安装包形态**，
  裸二进制无法注册：
  - Windows：`shell::defaultbrowser` 把当前可执行文件登记进 HKCU：
    `Software\Pinea\Capabilities`（ApplicationName/Icon、`.htm/.html`
    文件关联、http/https URL 关联）、`RegisteredApplications` 以及
    `PineaHTML` / `PineaURL` 两个 ProgID 的 `shell\open\command`；不写 HKLM、
    不请求提权。系统不允许应用静默接管，所以登记后用 `ShellExecuteW` 打开
    `ms-settings:defaultapps?registeredAppUser=Pinea` 定位到松针条目，由用户
    点「设为默认值」完成；状态读 `UrlAssociations\{http,https}\UserChoice`
    的 `ProgId`。
  - macOS：身份来自 `.app` 的 `Info.plist`（`CFBundleIdentifier` =
    `cn.zhangjh.pinea`、`CFBundleURLTypes` 声明 http/https、
    `CFBundleDocumentTypes` 声明 HTML）。设置时用 LaunchServices 的
    `LSSetDefaultHandlerForURLScheme`，系统要求确认时退回打开「桌面与程序坞」
    设置页；状态用 `LSCopyDefaultHandlerForURLScheme` 比对 bundle id。
    不在 `.app` 里运行时 `supported=false`。
  - Linux：身份来自用户级 `~/.local/share/applications/pinea.desktop`
    （`MimeType` 含 `x-scheme-handler/http(s)`、`Exec=<exe> %u`），图标写到
    `~/.local/share/icons/hicolor/256x256/apps/pinea.png`；设置走
    `xdg-settings set default-web-browser`（缺 xdg-settings 时退回
    `xdg-mime default`），状态用 `xdg-mime query default` 读回。全部用户级
    文件，不需要 root。
  卡片在窗口重新获得焦点时重查状态，以反映用户在系统设置里的改动。
  **静默程度由系统决定**：macOS（`LSSetDefaultHandlerForURLScheme`）和 Linux
  （`xdg-settings`）点一下即生效；Windows 自 10 起 `UserChoice` 带哈希校验、
  微软明确禁止应用改写（Chrome/Edge 也是同样两步），所以只能"登记 + 深链定位
  到松针条目"，用户再点一次「设为默认值」，不做哈希绕过（Win11 22H2+ 对
  http/https 已封堵且属非文档化行为）。
  启动时
  若"能设置 + 当前不是默认 + 用户没选过不再提醒"，首屏渲染完（700ms）后在
  **侧栏底部**（toast / 预算条同一块区域）出现一张提示卡片
  （`default_browser_nag`）：不铺遮罩、不占页面、不打断浏览；「去设置」复用
  `set_default_browser`，「不再提醒」把 `default_browser_prompt_dismissed = 1`
  写进 settings 表，之后启动不再弹；侧栏收起时（没有可放卡片的位置）本次跳过。发布形态
  随之一并调整：macOS 由 `scripts/package-macos.mjs` 组装 `Pinea.app`
  （优先用本项目的固定证书「Pinea Local Signing」签名，`PINEA_CODESIGN_ID`
  可覆盖，无证书才退回 ad-hoc）后打 dmg，Linux 由
  `scripts/package-linux.mjs` 产出带 `.desktop` / `install.sh` 的 tar.gz，
  Windows 仍是单个 exe。
  - 签名与 TCC：macOS 的「完全磁盘访问权限」等授权记录的是应用的
    designated requirement。ad-hoc 签名下这个要求就是可执行文件的 cdhash，
    每次构建都变，用户更新后会出现「开关仍勾选、实际读不到」；固定证书的
    要求是 `identifier + 证书根`，跨版本稳定，授权一次长期有效。证书为
    自签名（`CN=Pinea Local Signing`，codeSigning EKU，10 年），本机导入到
    登录钥匙串并设为 codeSign 信任；CI 通过 secrets
    `PINEA_MACOS_SIGN_P12` / `PINEA_MACOS_SIGN_PASSWORD` 导入临时钥匙串后
    以同名身份签名。万一签名要求仍发生变化（换证书、退回 ad-hoc），
    启动时 `chrome_import::reset_stale_tcc_on_upgrade` 会清掉失效授权，
    让用户重新添加一次。
  成为默认浏览器后系统会为每次点击新起进程（`pinea.exe <url>` /
  `.desktop` 的 `%u` / macOS 的 GetURL Apple Event）：`shell::single_instance`
  解析 http/https 链接与本地 .htm/.html 路径（转 `file://`），第二个进程经
  命名管道（Windows）或数据目录里的 unix socket（macOS / Linux）把链接交给
  已运行实例后立即退出；常驻实例的泵线程（`spawn_launch_pump`）在默认工作区
  新标签打开并前置窗口，避免两份 GC 同时写一份 SQLite。macOS 的链接走
  Apple Event 而非 argv，由 `AEInstallEventHandler(kAEGetURL)` 收下后进同一队列
  （Windows/Linux 的主流程已实测；macOS 分支只做了针对 darwin 目标的类型
  检查，未在真机验证）。

- 开发者工具（内嵌停靠，Edge 风格）：WebView2 / WebKit 均无跨平台停靠 API，
  分平台处理：
  - Windows：`OpenDevToolsWindow` 总会新建独立顶层窗口（`Chrome_WidgetWin_1`，
    属 msedgewebview2.exe 进程）。`shell::devtools` 在 `open_devtools` 后由
    工作线程轮询找新增的 DevTools 窗口，回主线程把它 `SetParent` 进主窗口内
    底部的裁剪容器 `PineaDevtoolsDock`（去掉 popup/caption 样式，`WS_CHILD`）；
    Chromium 自绘标题栏去除 `WS_CAPTION` 不会消失，故按 DevTools 的
    `Chrome_RenderWidgetHostHWND` 实测 inset 把窗口整体上移/左移、由容器裁掉
    标题栏与不可见 resize 边框。被裁掉的标题栏同时带走了 Chromium 自带的关闭
    按钮，因此面板顶部留出 `DOCK_BAR_H`（28 CSS px）的标题条：由壳 UI webview
    的 `#devtools-bar` 绘制（标题 + 关闭按钮，`close_devtools` 命令关闭），
    位置由 Rust 通过 `window.__pineaDockBar` 精确同步；裁剪容器从标题条下方
    开始。不用 Pinea 自绘 GDI 子窗口，是因为 WebView2 的 DirectComposition
    画面会盖住同进程 GDI 子窗口，标题条会不可见也点不到。页面 webview 通过
    `bounds_for` 扣掉面板高度
    （`DOCK_RATIO = 0.45`，按物理像素量化使 Win32 与 wry 边界一致），与面板
    上下分栏。窗口 resize / 侧栏折叠 / UI 缩放走 `apply_layout` →
    `devtools::layout_with` 重新锚定；切换标签、新建标签、关闭标签/webview
    与退出都会收起面板并恢复页面；用户点 DevTools 自带关闭按钮（或其内部
    `Ctrl+W`）时由 `EVENT_OBJECT_DESTROY` WinEvent 钩子发现并清理。壳 UI
    （`main`）webview 没有页面内容区，仍用独立 DevTools 窗口；
    `show_console` 只打开面板，不能自动切到 Console 页签（WebView2 无此 API）。
    默认永远是内嵌；用户按 **F12** 可把面板弹出为 WebView2 原生独立窗口，
    再按一次收回（关闭旧窗口重新打开再停靠，因同一窗口重新 `SetParent` 会让
    Chromium 合成器留白）。WebView2 自带 F12 / Ctrl+Shift+I 被
    `with_browser_accelerator_keys(false)` 禁用，故 F12 走 `src/ui/shortcuts.js`
    → `handle_menu("devtools_separate")` → `devtools::toggle_separate`；
    未启用引擎全部加速器（否则 F5/Ctrl+P 等会与共享快捷键表冲突），
    也不为低频场景增加快速查找/菜单入口。
  - macOS：WKInspector 停靠在标签 webview 内部底部（Edge 风格）。WebKit 停靠
    时会把被检查的 WKWebView 放大到 superview 大小，因此每个标签 webview 都
    套一个位于页面内容区、开启裁剪的 NSView 容器（`wrap_in_page_container`），
    停靠面板无法越过容器盖住侧栏；页面定位改由 `set_page_bounds_in` 同时移动
    容器与 webview。`showConsole` 在检查器显示后调用；F12 映射到同一动作 id
    （`shortcuts.rs` 原生 NSEvent 表）。
  - Linux：WebKitGTK 只提供独立 inspector 窗口，未内嵌；F12 同样只打开引擎
    自带 inspector（本来就是独立窗口）。
- 后置：分屏双页、画中画、阅读模式、翻译、手势（部分进模块第二批）。

### 6.1 无痕工作区（隐私模式）

形态：树里一个特殊工作区，同一时刻只有一个无痕会话。独立窗口要复制
整套外壳与预算归账；单标签混排的防泄漏面最大且用户易混淆，均不做。

- **会话语义**：会话内所有标签共享一套登录态（同 Chrome）；关闭工作区、
  关掉最后一个无痕标签或退出应用即销毁会话；不做崩溃恢复，
  `Ctrl+Shift+T` 恢复不了无痕标签。入口：`Cmd/Ctrl+Shift+N`、工作区菜单、
  右键链接/标签「在无痕工作区打开」、地址栏快速查找。以后若接系统默认浏览器
  等外部链接入口，必须默认进普通工作区，不能因当前停在无痕就落入会话。
- **引擎隔离**：macOS 用共享的 `WKWebsiteDataStore.nonPersistentDataStore`
  （注意 wry 在传自定义 `WKWebViewConfiguration` 时会忽略其 incognito
  标志，必须在配置上手动设置 data store；全会话共用一个 store 对象，
  冷存销毁 webview 不丢登录态，关闭会话释放 store 即清 Cookie/存储）；
  Windows 用 WebView2 `IsInPrivateModeEnabled`（wry `with_incognito(true)`）；
  同一默认 profile 的 InPrivate WebView 共享 OTR profile，但最后一个
  controller 关闭后 profile 会释放，因此 Windows 保留一个已加载无痕
  WebView 作为会话保活（GC Root），其余标签可正常冷存。共享、冷存后
  登录保持与关闭会话清除仍须真机验证。
- **不落盘清单**：无痕标签是纯运行时对象，不写 `nodes`；不写
  `history`/`closed_tabs`/`downloads` 记录/`site_permissions`（权限决定
  只记会话内）；zoom/scroll/title 只在内存；地址栏快速查找在无痕内
  不出普通历史/标签建议，普通工作区也搜不到无痕标签；不进 AI 上下文/
  索引/浏览记忆，MCP 工具层不可见，同步不带。去重只在会话内判，
  同 URL 的普通标签永不复用；页面新开标签留在会话内；无痕标签不能
  拖拽/固定/归档/移组，转出只能显式「在普通工作区打开」并提示开始
  记历史。
- **显式例外**（同 Chrome，UI 明示）：下载的文件本身留在磁盘，记录
  只在会话内；用户主动收藏会把页面存入普通工作区并持久保留。
- **模块**（后续模块接入时遵守）：广告追踪拦截照常（关掉反而更不隐私）；
  用户脚本默认关；按站代理、保险库等模块在无痕内的具体行为接入时逐项声明
  （现状：保险库在无痕页不注入脚本、不读写、不弹保存提示）。AI 与 MCP
  在无痕内全关，不得把无痕标签纳入上下文或工具视图。
- **GC**：无痕标签照常计入预算、温存/冷存；macOS 冷存后点回重载仍是
  登录态（store 由会话持有），Windows 靠保活 WebView 保持 OTR profile。
  普通工作区的预算面板只按数量/状态归账无痕标签，不显示标题与域名。
- **边界声明**：首次进入与起始页明示——不留本机记录，但不隐藏 IP，
  网站与网络运营方仍可见，登录后网站知道你是谁。

## 7. 内置模块

每个模块声明：激活档位、URL 范围、权限、资源预算；
资源面板单独记账，一键熔断。

激活档位（源自扩展三档配置思想）：

- **所有**：所有网页加载。
- **条件适用**：URL 名单等条件匹配时加载；无匹配标签时完全不加载。
- **手动**：点击/快捷键触发。
- **关闭**：暂时不使用。

模块只开放四种能力：网络拦截、脚本注入、读页面内容、触发系统动作。
每个模块有 CPU/内存预算，避免重蹈扩展常驻吃资源。

当前实现：广告拦截与 AI 通道各自以设置开关 + 独立记账（`ai_usage`）
落地，未建统一模块运行时；激活档位、能力白名单与统一熔断留待后续
有真实复用需求时再建。

### 7.1 MVP 必备

| 模块 | 档位 | 状态 | 说明 |
|---|---|---|---|
| 广告与追踪拦截 | 所有 | 已落地（两阶段） | adblock-rust + EasyList/EasyPrivacy/AdGuard Chinese，声明式过滤不跑 JS；Win 走 WebView2 请求拦截，Mac 走 WKContentRuleList（单列表上限 15 万条）；附 Cookie 弹窗自动拒绝（启发式） |
| 密码保险库 | 手动 | 已落地 | 内置加密保险库：保存提示、自动填充、强密码生成、TOTP、手动填充兜底；见 §7.4 |
| 用户脚本 | 条件 | 未实现（第二期/按价值评估） | 按 URL 名单注入 JS（替代 Tampermonkey 类需求）；可同步、可启停、注入时序可选 document_start 或加载后 |
| 按站代理规则 | 条件 | 未实现（第二期/按价值评估） | 按标签会话分流（profile + proxy_url），见下方实现说明；排在 MVP 末位 |
| 站点数据策略 | 所有 | 未实现（第二期） | 按站决定关标签是否清 Cookie/缓存，配合缓存配额 |
| 手动数据清理 | Win/Mac | 已落地 | 设置页按时间范围（全部/1h/24h/7d）勾选清理 HTTP 缓存、Cookie 与站点数据、浏览历史、Agent 任务历史；Win 走 `ICoreWebView2Profile2::ClearBrowsingData[InTimeRange]`（WebView2 1.0.1245.22+），Mac 走 `WKWebsiteDataStore.removeDataOfTypes`，Linux 未暴露 `WebsiteDataManager` 只清应用内 SQLite 记录 |

按站代理实现说明（规划项，当前薄壳未实现）：代理能力的作用域是
data store / environment，不是单个 webview，也不是单个请求。wry 的
`with_proxy_config` 在 macOS 上写入 `WKWebsiteDataStore` 的
`proxyConfigurations`（需 `mac-proxy` feature、macOS 14+），在
Windows 上拼成 `--proxy-server` 浏览器参数；WebView2 要求
「浏览器参数不同的 webview 必须使用不同 data directory」。

结论：按站代理 = 按标签会话分流，**不走本地转发代理**。命中代理
规则的域名，其标签在独立 profile_identifier 中创建并设置 proxy_url
（Windows 另需独立 data directory），同标签内的第三方子资源一并
走代理，符合站点可用性预期。代价是 Windows 上代理 profile 等于多
一组浏览器进程，因此最多一个代理 profile，内存代价在原型 V8 实测；
超预算则降级为全局代理开关。仅当需要「同一页面内第三方资源直连」
时才需要本地转发代理，该场景少见，明确不做。

### 7.2 第二批

翻译（手动，AI 翻译）、阅读模式（手动，可存入标签树归档）、
剪藏（手动，页面转 Markdown）、视频增强（条件，倍速/画中画/
后台播放保活与 GC 豁免联动）、深色模式（条件，按站记忆）。

### 7.3 明确不做

VPN（系统层的事）、深度下载管理器、需要后台常驻监听的功能、
同页面内按子资源分流的本地转发代理（见 7.1）。
后续模块不够用再添加。

### 7.4 密码保险库（2026-12-26 定版）

原计划 Bitwarden 薄桥接降级：Bitwarden 虽有官方云免费版（不需
用户自带服务端），但多注册一个账号、装 CLI/桌面端、维护解锁
会话的摩擦对 Chrome 迁移用户是劝退项。主路径改内置保险库，
体验对标 Chrome 内置密码管理器（桌面核心闭环），不追求对标
Bitwarden 全集（移动端、家庭共享、审计背书明确后置/不做）；
暂时不做移动端，不要求用户全平台都用松针。

**存储位置（关键澄清）**：密码条目**不存系统钥匙串**。条目以
密文存自有数据库 `vault.db`（应用数据目录，独立于 `pinea.db`，
隔离备份/导出/权限，随升级保留）；系统钥匙串只托管包裹后的
数据密钥（DEK）。iCloud 钥匙串与 Windows Credential Manager 都
没有 API 让第三方浏览器读取其中的站点密码，只能存取自家应用
写入的条目，因此系统钥匙串只能做密钥托管层，不能当密码管理器
直接用。

**分工（2026-12-26 明确）**：本地数据不丢靠同步 + 导出导入，
与系统钥匙串无关；钥匙串解决的是免密解锁体验与数据库被拷走时
的防护——若 DEK 只由主密码派生，拷走 `vault.db` 即可离线无限
暴力破解主密码；钥匙串包裹把密钥绑系统账号与硬件（Secure
Enclave / TPM），离线破解无从下手。DEK 明文存本地文件则加密
形同虚设，明确禁止。

| 问题 | 靠什么 |
|---|---|
| 条目存哪 | 自有数据库 `vault.db`，条目级加密 |
| 换机/重装不丢 | E2E 同步（WebDAV，免费）+ 加密导出导入 |
| 日常免密解锁 | 系统钥匙串包裹 DEK + 生物识别 |
| 跨平台恢复 | 主密码（Argon2id 派生包裹）+ 恢复码 |
| 数据库被拷走 | 钥匙串绑硬件，离线破解不可行 |

共同边界（明示）：同用户权限恶意软件在保险库解锁期间读内存，
是所有密码管理器的共同边界，靠自动锁定超时与系统安全兜底。

- **加密**：随机 DEK 以 XChaCha20-Poly1305（或 AES-GCM）条目级
  加密；标准算法与现成库，不自研密码学。DEK 被三把锁分别包裹：
  macOS Keychain（Touch ID 解锁）、Windows DPAPI + Windows Hello
  解锁、主密码经 Argon2id 派生包裹。主密码是跨平台与恢复的根，
  不能省；首次设置生成恢复码，界面明示主密码与恢复码全丢则
  数据不可恢复。
- **换设备/重装不丢**：开启 WebDAV 同步（免费，§8）时只同步密文条目 +
  主密码包裹的 DEK，云端零知识；新设备配置同一 WebDAV + 输入主密码即
  恢复，之后绑定本机钥匙串免密解锁（2026-12-27 已落地）。未开同步时靠
  加密导出备份恢复；卸载前界面提示导出。本地保险库文件在应用数据目录，
  正常升级不丢；系统钥匙串里的包裹密钥随系统账号保留，重装应用后可
  继续免密解锁（同机同系统账号）。
- **体验范围**：保存提示、自动填充、强密码生成、TOTP 内置免费
  （迁移门槛不收费，与广告拦截同理）；表单识别是体验上限
  （多步登录、SPA 动态表单、跨域 iframe），识别失败提供按域名
  手动填充快捷键兜底，把「自动失败」降级为「手动一下」。
  信用卡/地址填充、弱密码检查后置；泄露监测、家庭共享不做或
  远期。
- **迁移**：一键导入 Chrome/Bitwarden/1Password 导出文件（CSV/JSON）。
  永远支持加密导出，用户能带数据走。
- **Passkey**：走系统 WebAuthn 平台认证器（Touch ID / Windows
  Hello），不进保险库；保险库存 passkey 后置。
- **信任对冲**：密钥保管交苹果/微软系统能力，加密方案写公开
  设计文档（`docs/vault-crypto.md`）。

## 8. 同步：WebDAV + 端到端加密

国内浏览器（夸克/360/QQ）均为自有账号 + 自有服务器、非端到端
加密；松针不做账号体系，同步走 WebDAV：

- **传输与存储**：用户自备 WebDAV 存储，数据存用户自己的云盘/
  NAS，松针不运营同步服务器、不经手数据。国内预设坚果云
  （免费版流量配额对同步量绰绰有余），海外预设 Nextcloud/
  ownCloud/Koofr 等标准 WebDAV 服务，国内外同一套方案、同一
  代码路径，仅预设列表不同。先例：Floccus、Joplin、KeePass。
- **配置**：设置页选预设或填服务器地址 + 账号 + 应用密码
  （坚果云需单独生成第三方应用密码，附图文引导）；凭据存
  系统钥匙串。连接测试与首次同步在设置页内完成。
- **同步对象**：标签树（工作区/组/节点/收藏）、设置、模块
  配置、密码保险库密文条目与主密码包裹的 DEK（见 §7.4）；
  历史同步为可选开关（默认关，开启后同步最近 90 天）。
- **加密**：上传前本地加密，WebDAV 上只有密文，云盘厂商与
  松针都看不见内容。同步密钥与保险库统一一套主密码：主密码
  经 Argon2id 派生后分别包裹同步数据密钥与保险库 DEK；首次
  设置生成一份恢复码供离线备份；改主密码走包裹层重加密，
  不重加密全量数据；主密码与恢复码全丢则同步数据不可恢复，
  界面明示。
- **冲突合并**：树结构不能只用记录级 LWW——同一节点被两台
  设备移到不同组，LWW 会静默丢操作。移动、重命名、归档等
  树操作记为事件流做操作级合并（事件带设备 ID + 逻辑时钟，
  按因果序重放）；标量字段用时间戳 LWW；删除用墓碑标记，
  快照压缩时清理过期墓碑；离线变更排队，联网后推送。
- **同步语义**：只同步节点存在性与描述符；活跃/温存是设备
  本地状态，不同步。另一台设备上节点一律以冷存形态出现。
- **节奏**（2026-12-28 修订）：启动自动解锁后做一次完整同步
  （拉取 + 推送）；运行期本地变更防抖约 5 秒后只推送本地批次，
  不做定时远端轮询；远端拉取仅在启动、配置/解锁首同步与用户
  手动「立即同步」时执行。推送失败按 1 分钟起、最长 15 分钟
  退避。不做常驻长连接（WebDAV 无推送，且坚果云免费版有请求
  频率限制）。
- **文件布局**（WebDAV 无 CAS，并发写会互相覆盖）：事件流
  不做单文件全量重写。每次推送写一个新批次文件（设备 ID +
  序号），拉取时合并全部未见批次，合并后清理旧批次、保留
  最近 N 批与周期性快照；快照带版本号与 schema 版本，落后
  设备先快照后增量，schema 不兼容时只读提示升级。
- **主密码与免密同步**（2026-12-27 修订）：派生密钥只驻内存；
  锁屏/休眠清零；闲置超时（默认 4 小时，可调）清零。同步默认
  无感知：首次设置/新设备加入时输一次主密码（或恢复码），
  同步密钥随即交系统钥匙串托管（macOS Keychain / Windows
  DPAPI，与保险库 DEK 同级保护），此后启动自动解锁、后台同步，
  用户只在设置页看最近同步时间。主密码仍是跨设备恢复根。用户
  主动暂停同步清除本机钥匙串包裹，下次开启需重新输入主密码；
  钥匙串包裹失效（条目被删/换系统账号）自动回退主密码路径。
  无痕工作区不触发同步。
- **付费边界**：WebDAV 同步免费（存储是用户的、成本为零，
  收费卡同步只会把用户逼回 Chrome）。官方中继服务器（免
  配置、扫码加入、实时推送）为付费备选，暂不实现；用户量
  与信任建立后再评估。AI 订阅是主要收费项（§9.5）。
- 双平台看到同一棵树；某台机器上活跃的标签在另一台显示为
  冷存节点，点击即打开。

## 9. AI 模块

### 9.1 AI 接入：BYOK 与订阅额度双通道

- **BYOK 通道**：OpenAI 兼容接口为通用通道；Gemini 原生 Interactions
  API 已接入（按 Base URL 自动选择协议：`.../v1beta`、`.../v1beta/interactions`
  走 `x-goog-api-key` 与 `store: false` 的 step 事件流，`.../v1beta/openai`
  仍走兼容通道）；Anthropic 原生适配待接入。Key 存系统密钥存储（macOS 登录
  钥匙串 / Windows DPAPI 密文），不进同步数据。面向开发者与隐私敏感用户，
  成本透明、模型自选。
- **订阅额度通道**：Pro 订阅内含 AI 额度，用户免配置、免搞 Key
  即可用全部 AI 功能——免配置是大众付费的第一理由。服务端做
  模型路由与额度计量（见 §9.5），不留存页面正文与浏览数据。
- **多模型分工**：便宜模型做后台活（页面摘要、分类、监控比对），
  强模型做对话与 Agent 操作；界面显示本次调用 token 用量（BYOK，
  只取服务商返回的 usage，不估算花费、不做预算熔断，花费以服务商
  账单为准）或剩余额度（订阅，服务端计量并封顶/熔断）。
- **入口与配置**：AI 配置是全局的，不专属于对话面板。顶栏 AI 入口与
  设置、资源预算同级，打开独立的「AI 助手」配置浮层（模型、Key、用量、
  页面上下文总开关；后续的隐私、代理权限与审计也归这里）。右侧对话
  面板由顶栏按钮或 `Mod+Shift+A` 唤起，面板内齿轮只是打开同一配置
  浮层的快捷方式。
- **参与方式**：右侧对话面板就当前页带定位问答、总结/翻译本页、提取
  表格；划词快捷动作（解释、翻译、总结、提取）在页面选区上方弹出气泡；
  地址栏 `@ai` 提问或下达任务随任务代理接入。
- **上下文**：默认只带当前页顶层文档正文（段落编号 `[pN]`，回答中的
  引用可点击跳回原文段落并高亮）与选中文本；「页面上下文」可整体关闭；
  历史/收藏检索、跨页综合须用户显式勾选带入，敏感工作区可整体关闭
  AI 上下文。

### 9.2 浏览器对 AI 友好：统一工具层

内部先建一层工具 API，内置助手与外部 Agent 共用：

- **读**：页面正文提取、结构化快照（元素带引用编号，AI 按编号
  操作，不靠截图猜坐标）、标签树查询、历史与书签关键词检索、截图。
- **写**：打开/关闭/归档/分组标签、导航、点击、填表、下载、剪藏。
- **对外暴露**：本地 MCP Server（仅监听本机、令牌鉴权），
  外部 Agent 可调用浏览器、用用户登录态干活。
- **能力边界（明示）**：注入脚本只作用于顶层文档与同源 iframe；
  跨域 iframe 内容既不可读也不可操作，结构化快照在该区域会出现
  空洞，截图可覆盖但无法据此操作。此限制来自同源策略，任何基于
  系统 WebView 的方案都无法绕开。
- **WebMCP 客户端**：网页可通过 `document.modelContext.registerTool()`
  声明工具（目前为社区组草案，Chrome/Edge 实验中）；站点声明了
  工具就优先用工具，没有再走快照操作。

### 9.3 AI 应用场景（2026-12-25 定版）

定版原则：AI 场景长在**页面内容与用户任务**上，不长在标签上。
冷存标签本就不占资源，整理它省不了什么；标签之间大多独立无关，
跨标签综合是演示大于实用的伪需求。因此标签中心型 AI（标签管家、
组简报）降级为小功能。浏览器的真正优势是三样：当前页面的完整上下文、用户的登录态、
用户的浏览历史。竞品分层（页面问答 → 跨标签综合 → 替用户操作
网站 → 记住工作上下文）中，「浏览器里塞个聊天框」已被证明撑不起
独立浏览器（ChatGPT Atlas 2026-08 退役）；活下来的 Comet 靠研究
工作流、Dia 靠 SaaS 产出工作流，都是具体任务场景。

旗舰场景五项，按落地顺序：

1. **任务代理 Task Agent（主打）**：用户说目标，AI 在真实登录态
   里跨站操作——订机票酒店、跨站比价下单、重复表单与申报、
   电商后台批量操作、SaaS 数据搬运（没有 API 的老系统，浏览器
   是唯一入口）。付款、提交、发送、删除前停下等人工确认。
   原生浏览器的结构优势在此兑现：DOM/accessibility tree/网络
   请求/下载/弹窗原生可见，不靠截图猜页面；多标签并行受资源
   预算护航，任务标签用完自动冷存；agent 卡住（验证码、支付、
   模糊决策）时标签切到用户面前，点一下继续，人机接力无割裂。
   执行可视化：每一步做什么、点了哪里、为什么实时可见，任务
   日志可回放、失败定位到步。常用任务可存为模板（Skills）一键
   复用，后续开放模板分享。
2. **页面深度理解 Page Copilot**：长论文、财报、合同、API 文档、
   视频的带定位问答——「自动续费条款在哪、违约金怎么算」，答案
   引用原文段落可跳转；翻译、术语解释、表格提取归此类。
   入场券功能：没有就别叫 AI 浏览器，但不做差异化宣传主线。
   边界：只读当前页顶层文档可见正文，跨域 iframe 不提取；不带入
   历史/收藏等其他数据。
3. **哨兵监控 Sentinel**：监控页面实质变化（价格、库存、政策
   条款、竞品更新、报名开放），语义 diff 说明变了什么、要不要
   行动；进阶为行动闭环（降价/放票直接进购物车锁单等付款）。
   范围约束沿用旧定版：冷存标签 WebView 已销毁，后台检查靠
   定时唤醒重载（成本高、易被反爬）或 HTTP 抓取（SPA/需登录
   页面无效）；只承诺 RSS、公开 API、静态页类监控，需登录 SPA
   监控靠定时任务在用户在线时执行或云端代跑（Pro），不假装全能。
4. **个人记忆 Personal Recall**：「上个月看过讲本地推理优化的
   博客在哪」——在浏览历史与收藏上做语义检索，回答带出处。
   索引本地建（SQLite），问答可走 BYOK，历史不出门；只索引标题/URL/
   用户标记与本地提取的关键词，不做全量页面正文摘要与 embedding
   外发，成本与隐私代价封顶。Chrome 历史只有关键词匹配，此 gap
   真实存在。
5. **网页数据工坊 Data Extractor**：任意列表页/表格/商品页抽成
   结构化数据导出 CSV/JSON，竞品价格表定时更新到用户表格。
   页面已渲染、登录态现成，反爬页面在浏览器里就是正常访问；
   小 B 用户愿意为这类苦力活付费。

AI 沙盒工作区保留：Agent 默认在隔离工作区操作，结果以待审清单
呈现，确认后才合并到正式工作区；外部 MCP Agent 也走此通道。

明确不做：主动弹窗建议、全量历史自动上传分析、AI 自动发送/
提交/付款（永远人工拍板）、以标签整理为卖点的 AI 功能。

### 9.4 权限与安全

- 三级授权：只读自动放行；导航、开标签默认放行；
  点击提交、填表、付款、删除必须人工确认，可按域名设白名单。
- 提示注入只能纵深防御，不能承诺「一律不执行」。缓解清单：
  内容来源标注（页面内容与用户指令分区）、结构化输出隔离、
  工具最小权限、高风险动作强制确认、审计日志、域名白名单。
- 全部 AI 操作进审计日志，一键熔断；AI 操作时标签有可见标记，
  用户随时可接管。

### 9.5 付费模式（2026-12-25 定版方向）

前提修正：素言付费云语音无人买单的教训不平移到浏览器。素言卖的
是输入法的可选增值功能，浏览器是全天候主力工具，AI 与同步是核心
工作流，付费意愿不在一个量级；Comet、Dia 已验证 AI 浏览器订阅制
成立。因此不自我设限：云服务、订阅、AI 额度都可做，隐私叙事从
「无厂商云」升级为「端到端加密 + 可选 BYOK/本地模式，数据主权
在用户手里」。

结构：**订阅为主、买断为辅、团队版后置**。

- **免费版**：浏览、标签树、资源治理全套（硬上限、预算面板、
  冷存回收）、广告拦截、基础 AI（每日少量额度或 BYOK）。
  原则：定位承诺的东西不收费——资源可控是第一卖点，锁进付费版
  等于自毁叙事；免费版须好用到用户愿意设为主力浏览器。
- **Pro 订阅（主推）**：参考价 ¥29/月或 ¥199/年，海外 $12/月
  （定价待预售验证）。包含：AI 全功能额度（任务代理、页面理解、
  哨兵、个人记忆、数据工坊，免配置）；官方同步中继（免配置版同步，备选未实现；WebDAV 同步免费，
  见 §8。叙事是「同步不要账号、数据存你自己的云盘，松针收费
  因为 AI 干活，不卖数据」）；MCP 写入与云端
  agent 任务（定时/监控任务关机也跑）；身份隔离工作区、自动化
  规则。BYOK 用户订阅打折（参考 ¥19/月）：自带模型成本，只卖功能，
  毛利最高。
- **买断版**：参考价 ¥499 一次性，解锁全部本地功能（MCP 写入、
  隔离、自动化、检索进阶），不含 AI 额度与云同步，AI 走 BYOK。
  给订阅反感者与隐私极端派出口，同时作价格锚点。离线签名
  License Key，不依赖验证服务器。
- **团队版（后置）**：参考价 ¥49/人/月，共享工作区、团队标签库、
  统一配置与管理员策略；卖给投研小组、跨境电商、律所等标签与
  任务重度组织。另可卖迁移/定制规则等服务（卖时间，不卖软件）。

AI 成本控制：分层模型路由（日常对话/摘要/分类走便宜模型，深度
研究与任务代理走强模型）；额度按「任务次数」计而非 token，用户
感知清晰、成本可控；不设步数/花费上限、异常熔断与用户随时停止。

不做：默认搜索引擎分成/广告（除非明示且用户可选，否则砸信任）；
把资源治理、广告拦截、安全更新锁进付费版。

验证顺序：免费版攒基数 → 先交付 P1-3 页面理解最小版，有可感知的 AI
功能后再挂 Pro 预售页（早鸟价）测付费意愿，预售转化率才是最真实的
定价信号；AI 额度是最先要做的付费功能（WebDAV 同步免费），MCP 云端
任务与团队版后置。

## 10. 架构草图

```text
外壳 UI（垂直侧栏标签树 / 地址栏快速查找 / 资源面板 / AI 配置浮层 / AI 面板）
  └─ Rust 核心（UI 事件循环 / 工作线程池 / 后台队列分离，见第 19 节）
       ├─ 标签 GC 调度器 + 预算账本
       ├─ 数据层：标签树 / 设置 / 模块配置（SQLite）
       ├─ 同步引擎（WebDAV，加密存取）
       ├─ 模块运行时（三档激活、能力白名单、预算与熔断；规划，未实现）
       ├─ AI 层：BYOK/订阅额度双通道、多模型路由、任务代理执行引擎
       ├─ 工具层：读/写工具 API → 内置助手 + 本地 MCP Server
       └─ 引擎适配层：创建/冻结/销毁标签、导航/弹窗/下载/权限事件、
          脚本注入、请求拦截
            └─ 系统 WebView（WebView2 / WKWebView）
```

用户可见文本双语：领域层只出结构化信息（错误码 + 步号），
文案由注入层按当前语言生成，不硬编码单语；中英资源同步。

## 11. 风险与验证原型

验证清单、通过阈值与 Plan B 统一维护在第 18 节一份表；
原型操作细节见 prototype/README.md，不再多处维护清单。

## 12. MVP 范围

现状摘要（范围与排期以 `docs/remaining-tasks.md` 为准）：

- **第一期已落地**：M1 浏览外壳、M2 标签树与数据层（含 Chrome 书签/历史
  导入）、M3 GC 与预算面板、M5 广告拦截（两阶段）、内置加密保险库、
  WebDAV 端到端加密同步、内置更新与三平台发布链路。
- **P1-1 BYOK 接入**：流式对话通道、Key 系统密钥存储、token 用量统计
  （近 30 天窗口；不做费用估算与预算熔断），已实现（待提交）。
- **P1-3 页面理解最小版**：当前页带定位问答、翻译、表格提取与划词动作，
  已实现（待提交）。
- **P1-2 任务代理**：v1.2.0 落地单标签最小闭环（结构化快照与动作集、
  步骤可视化、人工确认、审计日志与一键熔断），v1.3.0 扩展多标签
  （开 / 切 / 关标签、起始页无绑定下发、静默执行、全局运行条、任务续跑、
  结果 Markdown 表格）；任务模板仍在规划中。
- **规划中（P1）**：任务模板（P1-2 剩余）、
  哨兵/个人记忆/数据工坊（P1-4）、订阅额度与 Pro 预售（P1-5，预售页排在
  P1-3 之后）。
- **第二期 / 第三期**：用户脚本、按站代理、站点数据策略、工作区隔离
  身份 UI、工具层与本地 MCP Server、第二批模块（翻译/阅读模式/剪藏/
  视频增强/深色模式）等，见 remaining-tasks 附录。
- 平台顺序：双平台是产品目标；macOS 与 Windows 均已实机验证，并有
  真机资源基准（`docs/resource-bench-report.md`）。

## 13. 项目开源情况

- 商标与域名核查（松针 Pinea 初步检索未发现同类占用）。
- 是否开源（当前仅源码发布流程已定：GitHub 公开 pinea-site 发 Release；
  本仓库不开源，网站待建设，域名使用：pinea.zhangjh.cn）。

## 14. 竞品基线

收益论证的对比对象不是 Chrome 默认值，而是已具备冻结/回收的
现成方案：Chrome Memory Saver、Edge Sleeping Tabs、Arc、Zen、
SigmaOS、Vivaldi。它们已有垂直标签、分组、工作区与睡眠回收。
松针相对它们的净增量必须逐项成立：

- 标签数硬上限与归账透明度（竞品只给模糊档位）；
- 两级标签树统一标签/书签/保留页（竞品三者分离）；
- 原生自动任务 agent + BYOK/订阅双通道 + MCP 工具开放（竞品 AI 多为自有模型云端执行）；
- 模块条件激活（竞品同类能力需靠多个扩展叠加，常驻吃资源）。

任一增量在原型或第一期不成立，立项理由相应削弱，需复评。

## 15. 扩展替代（可选，非承诺）

2026-12-25 定版：放弃 Chrome 扩展兼容。技术上双引擎无法统一扩展宿主
（WKWebView 无扩展机制；WebView2 底层虽是 Chromium，但不开放扩展加载），
而自带内核 + 自建扩展宿主会推翻「不内置引擎」的立身之本。产品上评估后
不存在「必须依赖某个扩展」的场景，因此兼容体系的收益不抵其代价。

**2026-12-28 补充定版：扩展生态由内置 AI 智能功能补齐，不做常驻 AI 扩展。**
不设扩展宿主、不提供「常驻 AI 插件」形态；原本需要靠扩展完成的任务，由
内置 AI 助手在统一工具层（§9）上按需完成（如内容摘要/翻译/提取/改写、
表单填写、信息比对），界面不常驻额外进程，权限按调用逐项授予。理由：
（1）常驻扩展/AI 常驻模块本身就是资源与权限负担，与产品「资源可控、
数据主权」的立身之本冲突；（2）按需调用比常驻脚本更易审计与约束
（调用进审计日志、可授权、可撤销）。边界须对外明示：

- **可合理覆盖**：内容处理与按需任务类（翻译、摘要、提取、改写、表单
  填写、简单自动化），以及原本靠扩展实现的广告拦截、密码管理、划词
  工具等——这些已按内置功能独立落地（广告拦截、密码保险库为内置模块，
  不走 AI）。
- **不覆盖**：依赖在特定站点持续注入 UI/脚本的深度定制扩展、企业内网
  插件、依赖扩展登录态的第三方工具、每次必须走固定交互路径的高频
  工作流（AI 存在延迟与不确定性）。
- 在 AI 能力实际交付前不对「扩展都能替代」作承诺；该策略的对外话术
  见 `docs/promotion.md` FAQ「扩展怎么办」。

结论有两条直接约束：

- **不承诺覆盖扩展生态**，也不对外承诺「Chrome 扩展都能找到对应功能」。
- **不为「替代某个扩展」设排期义务**。下表只是同能力方向参考，是否实现、
  何时实现取决于功能自身价值；未实现即视为不做，不留悬空迁移承诺。

| Chrome 扩展类 | 松针对应能力 | 归属 |
|---|---|---|
| 广告拦截（uBlock 等） | 内置拦截模块 | 已落地（PR #38/#39） |
| 密码管理器（Bitwarden） | 内置加密保险库（Bitwarden/1Password 一键导入） | 已落地（PR #40） |
| 用户脚本（Tampermonkey） | 用户脚本模块（脚本可导入） | 可选，按价值排期 |
| 代理切换（SwitchyOmega） | 按站代理规则 / 全局开关 | 可选，按价值排期 |
| 翻译 | AI 翻译模块 | 可选，按价值排期 |
| 剪藏/稍后读 | 剪藏模块 + 标签树归档 | 可选，按价值排期 |
| 视频倍速 | 视频增强模块 | 可选，按价值排期 |
| 书签/历史 | Chrome 导入 + 历史表 | 第一期（已落地） |
| 书签持续同步 | 不做：只一次性导入，Chrome 端新增书签不回流 | 明确不做 |

导入范围：书签、历史（一次性导入），已落地模块的规则，以及
Bitwarden/1Password 密码条目（导入内置加密保险库）。

## 16. 安全威胁模型（重点：本地 MCP Server）

本地 MCP Server 是「用用户登录态替外部 Agent 干活」的接口，
是全产品最危险的面。设计约束：

- 传输形式：本地 HTTP（MCP streamable HTTP）。仅监听 127.0.0.1
  挡不住浏览器内任意网页发起请求，必须校验 Origin/Host 头
  防 DNS rebinding（Ollama 曾被此打穿）。判定规则：带 Origin
  的请求必须命中白名单，否则拒绝；不带 Origin 的请求（命令行
  Agent 的常态）只校令牌，不因缺头而拒绝。令牌只接受
  Authorization 头，不接受 query 参数（避免进日志与浏览器历史）。
- 令牌短期化：钥匙串防不住同用户进程读取，不构成缓解。
  改为短期令牌（默认 1 小时）+ 每会话用户在界面确认；
  每个外部 Agent 单独令牌与权限集，互不共享，可轮换可吊销。
- 权限集与域名白名单的映射形式：每个 Agent 一份策略记录
  {工具集, 域名白名单, 写操作级别, 有效期}，界面可视化编辑，
  默认只读 + 空白名单（任何域名访问都需确认）。
- 恶意本地进程拿到令牌等于拿到用户登录态：令牌发放须用户
  在界面内显式确认，显示 Agent 名称与权限范围；异常调用量
  告警并可一键吊销全部令牌。
- 域名访问白名单与速率限制；写操作白名单（默认只读 +
  开标签，提交/填表/删除逐项授权）。
- 全部调用进审计日志；沙盒工作区为外部 Agent 默认落点。
- 同步加密密钥、BYOK Key、保险库解锁密钥（DEK 及其钥匙串包裹）
  三者隔离存储，互不进入对方通道；Key 不进同步数据、不进日志。

## 17. 发布与签名

- 签名（2026-12-28 定版）：**明确不买商业证书**，macOS 未公证、
  Windows 未签名，与素言同一模式；官网下载区、FAQ 与推广文章讲清
  原因并给出打开方式（对外口径见 `docs/promotion.md` §6）。
- 分发：官网仓库 zhangjh/pinea-site 的 GitHub Releases；tag 推送
  触发 release 工作流，三平台构建后上传并设为最新。
- 自动更新：内置更新已实现（`src/rust/update.rs`，启动 + 每日读
  releases Atom，关于页「重启并更新」）；不做更新包验签。
- Google「用 Google 登录」类站点被嵌入式 WebView 拒绝时走系统浏览器
  跳转回跳（§6）。

## 18. 验证成功标准与 Plan B

原型验证须有通过阈值，否则无法决策。起始阈值（实测后校准）：

| 项 | 阈值 |
|---|---|
| 多 WebView 创建/切换/销毁 | 10 标签循环 50 次无崩溃、无残影（原型「压测」按钮，about:blank 测生命周期；另跑一轮真实站点查残影） |
| IME 中文输入 | 双平台拼音输入、候选窗定位、组合文本无异常（第一批验证） |
| 焦点/拖拽/右键/缩放/全屏 | 双平台逐项可用 |
| 事件边界（外壳 UI vs 子 WebView） | 页面聚焦时菜单快捷键（Ctrl+K / Ctrl+Tab / Ctrl+W）全部生效；鼠标移入 webview 后侧栏悬停展开仍能收起；标签可从侧栏拖入页面区域。任一项不成立则单窗口形态不成立，见 Plan B |
| 冷存回收 | 净回收率：冷存后相对峰值的增量回收 ≥70%；mac 残留绝对值 ≤ 标签数 ×45MB（Mac 真机实测残留已复核，见 `docs/resource-bench-report.md`） |
| 冷恢复延迟 | 点击到 load p50 < 2.5s，或相对 Chrome 同页冷启动慢 <30%（注入 timing 实测，非 invoke 耗时；口径为无预加载的裸恢复上限） |
| 温存 A：隐藏节流 | hide / 移出可视区 / 1x1 三种模式，隐藏标签 CPU 有可测差异；若无差异说明引擎不响应隐藏，温存档不成立 |
| 温存 B：冻结增量 | Windows `TrySuspendAsync` 相对隐藏节流的额外 CPU 降幅可测；mac 无对应能力，跳过此档、只留活跃/冷存两级 |
| 启动 | 冷启动到可输入 < 2s |
| 常用站点兼容（V4） | 常用站点清单 20 个，登录/视频/支付三类各至少 2 个通过 | 
| Google OAuth 跳转（V5） | 第三方「用 Google 登录」能识别拦截并完成系统浏览器跳转回跳 |
| 广告拦截（V6） | 双平台规则生效，清单站点无误杀（登录/支付流程可用） |
| 密码保险库（V7） | 解锁态填充用户名/密码/TOTP 成功，锁定后拒绝填充（已落地并有实机验收，见 `docs/vault-verify.md`） |
| 按站代理 profile（V8） | Windows 代理 profile 需独立 data directory，实测多一组浏览器进程的内存代价；超过预算则降级全局代理开关 |

Plan B（任一验证项失败的退路，事先写清）：

- 多 WebView 不可用/IME 无解：退到「单 WebView + 标签切换时
  销毁重建」（冷存模型天然兼容，牺牲温存与秒切），
  或 fork wry 自行维护补丁；仍无解则评估 Electron（接受
  自带 Chromium 的体积与内存代价，产品定位需重估）。
- 事件边界不成立（快捷键/拖拽/悬停无法跨子 webview）：外壳
  改为原生视图（非 webview）实现，或退到「每个标签一个
  WebviewWindow」的多窗口形态；两者都显著增加双平台原生开发量，
  需重估排期与 MVP 范围。
- mac 冷存残留过大：mac 上提高冷存门槛、减少常驻节点，
  或接受残留并在预算面板明示；不承诺的口径已在 4.3 修正。
- 按站代理接线失败：降级全局代理开关。
- 同步走 WebDAV：默认由系统钥匙串托管免密同步；未开同步时以加密
  导出导入兜底。

## 19. 架构边界补充

- Rust 核心不是单线程进程：UI 事件循环、GC 调度、同步加解密、
  AI HTTP、DOM 提取分线程池运行，重任务（加解密、索引构建）
  进独立工作线程并有队列上限，避免与 UI 争抢。
- BYOK 是远程 API，本地无「AI 进程」；AI 调用量由 token/任务计数统计
  （订阅通道由服务端计量与封顶/熔断）；历史表只做关键词检索。个人记忆（P1-4，规划中）只
  索引标题/URL/用户标记与本地关键词，不做全量正文 embedding 外发。
