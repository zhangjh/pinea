# 松针 Pinea

收放有度，针针有数。

松针是一款轻量、AI 原生的桌面浏览器：不自研引擎、不兼容 Chrome 扩展，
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
npm run build        # 生成 release 安装包并收集到仓库根目录 package/
npm run build:debug  # 生成调试安装包并收集到 package/（文件名带 -debug）
npm run check        # 仅做 cargo check
```

## 测试

```bash
cd app
npm run test:rust    # Rust 单测（cargo test --lib）
npm run test:unit    # 共享快捷键映射表、字号档位一致性（Node 内置测试）
npm run test:ui      # Playwright 驱动真实 app/ui（mock __TAURI__ 桥）
npm test             # test:unit + test:ui
```

- UI 功能测试直接加载 `app/ui` 的真实 `index.html`/`app.js`/`app.css`，在页面里注入模拟的 `window.__TAURI__` 记录 `invoke` 调用与事件推送，覆盖地址栏、命令面板、标签切换、设置页、资源与预算、历史、下载、页内查找、站点权限、起始页与快捷键。
- 浏览器使用系统安装的 Google Chrome（Playwright `channel: 'chrome'`），不下载 Playwright 自带浏览器；本机与 GitHub Actions 的 `ubuntu-latest` 均已预装。
- CI（`.github/workflows/ci.yml`）在 push 到 `master` 与 PR 时运行：Rust 单测在 ubuntu / windows / macos 三平台执行，前端单测与 UI 功能测试在 ubuntu 执行。

本地构建的安装包（NSIS exe / DMG）统一移动到仓库根目录的 `package/` 成品目录（已加入 .gitignore）。

注意：直接 `cargo build --release` 会因缺少 `tauri/custom-protocol` 特性而白屏，请使用 `npm run build` 或
`cargo build --release --features tauri/custom-protocol`。

## 发布

版本号唯一维护在 `app/package.json`：`tauri.conf.json` 直接读取该文件，构建/发布脚本会把版本同步到
`Cargo.toml`、`Cargo.lock` 与 `package-lock.json`。

发布工作流位于本仓库 `.github/workflows/release.yml`：在源码仓库内构建，最后把 Release 与安装包发布到
公开的官网仓库 [`zhangjh/pinea-site`](https://github.com/zhangjh/pinea-site) 的 Releases。需要在本仓库配置
Secret `PINEA_SITE_TOKEN`（对 `zhangjh/pinea-site` 有写权限的 GitHub token）。

1. 修改 `app/package.json` 的 `version` 并提交。
2. 在 `app/` 下运行 `npm run release`。
   - 若提示版本同步产生的派生文件未提交，提交后重新运行即可。
3. 输入多行 release notes，按 `Ctrl+D` 结束（Windows / macOS / Linux 统一）。
4. 脚本创建 annotated tag `v<version>` 并推送，触发本仓库的 Release 工作流：
   - Windows：NSIS 安装包（`-setup.exe`）
   - macOS：Apple Silicon + Intel 通用 DMG
   - 在工作流中构建完成后，于 pinea-site 创建/更新 GitHub Release（tag 为 `v<version>`）并上传安装包

需要重新构建已发布的版本时，可在 GitHub Actions 中手动运行本仓库的 Release 工作流并填入对应 tag。

覆盖已有版本重新发布：`npm run release -- -u`（`-u` 会把本地 tag 移动到当前提交并强制推送；工作流会更新 pinea-site 中已有的 Release 并替换同名安装包）。

状态：Phase-1 MVP 壳开发中（Windows + macOS）。
