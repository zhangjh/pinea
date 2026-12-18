# 栖枝验证原型

目的：在投入正式开发前，验证设计方案中风险最高的几个点。
原型只做验证，不做产品功能；代码不进正式版。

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
- 顶部内存读数每秒刷新：本进程 + 子进程 RSS 合计（MB），
  用来观察打开/冷存前后的内存变化。注意 RSS 合计含共享页，
  只看趋势不看绝对值。
- 「一键打开测试组」打开 10 个常见重型站点；「全部冷存」逐个销毁。

## 记录结果

每项验证后把平台、数值、结论补到本文档下方「验证记录」，
并同步回 docs/design.md 的风险章节。

## 验证记录

（待填写）
