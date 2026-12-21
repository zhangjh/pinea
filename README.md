# 栖枝 Qizhi

标签有枝可栖。

栖枝是一款轻量、AI 原生的桌面浏览器：不自研引擎、不兼容 Chrome 扩展，
用标签生命周期治理（GC）锁死资源上限，用两级标签树组织全部浏览资产，
内置 BYOK AI 助手，并通过统一工具层与本地 MCP Server 对 AI 开放浏览器能力。

- 平台：Windows + macOS，双平台同一套方案
- 引擎：Tauri 2 + 系统 WebView（Windows WebView2 / macOS WKWebView）
- 设计文档：[docs/design.md](docs/design.md)
- 验证原型：[prototype/](prototype/README.md)

## 目录结构

```
app/                  应用本体
  package.json        脚本与 Tauri CLI 版本锁定（无前端构建步骤）
  ui/                 纯静态界面（index.html + app.css + app.js，直接嵌入）
  src-tauri/          Rust 端：窗口、标签 webview 管理、GC、权限、会话
docs/                 设计文档与 Phase-1 MVP 范围
prototype/            隐藏式 webview 方案的验证原型
```

## 开发

前置：Rust 稳定版工具链、Node.js 18+；Windows 需 WebView2 运行时（Win11 自带），macOS 需 Xcode Command Line Tools。

```bash
cd app
npm install          # 安装 @tauri-apps/cli
npm run dev          # debug 运行（嵌入 ../ui，无热更新）
npm run build        # 生成 release exe 与 MSI / NSIS 安装包
npm run check        # 仅做 cargo check
```

注意：直接 `cargo build --release` 会因缺少 `tauri/custom-protocol` 特性而白屏，请使用 `npm run build` 或
`cargo build --release --features tauri/custom-protocol`。

状态：Phase-1 MVP 壳开发中（Windows + macOS）。
