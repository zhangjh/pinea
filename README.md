# 松针 Pinea

收放有度，针针有数。

松针是一款轻量、AI 原生的桌面浏览器：不自研引擎、不兼容 Chrome 扩展，
用标签生命周期治理（GC）锁死资源上限，用两级标签树组织全部浏览资产。

- 已落地：标签 GC 与预算面板、两级标签树（工作区/标签组/收藏/历史）、无痕工作区、
  广告与追踪拦截、内置加密密码保险库、Chrome 书签与历史导入、WebDAV 端到端加密
  同步（免费，数据存用户自备云盘/WebDAV）、内置更新与三平台发布链路
- 开发中：内置 BYOK AI 助手（独立配置浮层与通道已落地）、页面理解最小版（当前页带定位问答、翻译、表格提取、划词动作）与任务代理最小闭环（结构化快照与动作集、步骤可视化、人工确认、审计日志）；规划中：多标签任务、统一工具层与本地 MCP Server（见 `docs/design.md` §9）
- 平台：Windows + macOS，双平台同一套方案（均已真机验证）
- 引擎：tao 0.38 + wry 0.58 + muda 0.22 自建薄壳 + 系统 WebView（Windows WebView2 / macOS WKWebView），不内置 Chromium，框架层不向页面注入运行时
- 设计文档：[docs/design.md](docs/design.md)；迁移记录：[docs/migration-wry.md](docs/migration-wry.md)；任务与现状：[docs/remaining-tasks.md](docs/remaining-tasks.md)

## 目录结构

```
src/                  桌面端源码
  ui/                 纯静态界面（index.html + app.css + app.js + shortcuts.js，直接嵌入外壳）
  rust/               Rust 端：薄壳（shell/：窗口、webview、IPC、菜单、资产协议）、
                      标签管理、GC、权限、会话、数据库
resources/icons/      应用图标（由 design/logo 生成，供窗口图标与打包使用）
scripts/              版本同步、产物收集、发布脚本
tests/                Node 单测与 Playwright UI 功能测试
docs/                 设计文档与迁移方案
package/              本地构建产物收集目录（已加入 .gitignore）
```

## 开发

前置：Rust 稳定版工具链、Node.js 18+；Windows 需 WebView2 运行时（Win11 自带），macOS 需 Xcode Command Line Tools（并使用 macOS 11+ 的 WKWebView 缩放 API）。

```bash
npm install            # 安装开发依赖（测试用）
npm run dev            # cargo run --manifest-path src/Cargo.toml（debug，嵌入 src/ui/，无热更新）
npm run build          # 同步版本 → cargo build --release → pinea(.exe) 收集到 package/
npm run build:debug    # 同步版本 → cargo build（debug）→ pinea-debug(.exe) 收集到 package/
npm run package:macos  # 同步版本 → cargo build --release → dist/pinea-v<version>-macos-<arch>.dmg
npm run package:linux  # 同步版本 → cargo build --release → dist/pinea-v<version>-linux-<arch>.tar.gz
npm run check          # 仅做 cargo check
```

说明：

- `cargo build --release` 即可得到可直接运行的可执行文件；macOS `.dmg` 与 Linux `.tar.gz` 由 `npm run package:*`（或 CI release 工作流）生成。签名口径：明确不买商业证书——Windows 未签名、macOS 未公证（仅用固定本地证书 `Pinea Local Signing` 稳定系统授权，缺失时退回 ad-hoc），打开方式见官网说明（`docs/design.md` §17）。
- 应用数据目录与旧版一致：Windows `%APPDATA%\cn.zhangjh.pinea`（`pinea.db`）与 WebView2 profile `%LOCALAPPDATA%\cn.zhangjh.pinea\EBWebView`，macOS `~/Library/Application Support/cn.zhangjh.pinea`，直接沿用历史、会话与登录态。
- 工作区页面不注入任何框架运行时；只有外壳页面（`pinea://` 资产）通过 `window.__PINEA__` 与 Rust 通信。

## 测试

```bash
npm run test:rust      # Rust 单测（cargo test --lib）
npm run test:unit      # 共享快捷键映射表、字号档位一致性（Node 内置测试）
npm run test:ui        # Playwright 驱动真实 src/ui/（mock window.__PINEA__ 桥）
npm test               # test:unit + test:ui
```

- UI 功能测试直接加载 `src/ui/` 的真实 `index.html`/`app.js`/`app.css`，在页面里注入模拟的 `window.__PINEA__` 记录 `invoke` 调用与事件推送，覆盖地址栏与快速查找、AI 配置浮层与右侧对话面板（页面问答/引用定位/表格/划词/任务代理步骤与确认）、标签切换、设置页、资源与预算、历史、下载、页内查找、站点权限、起始页与快捷键。
- 浏览器使用系统安装的 Google Chrome（Playwright `channel: 'chrome'`），不下载 Playwright 自带浏览器；本机与 GitHub Actions 的 `ubuntu-latest` 均已预装。
- CI（`.github/workflows/ci.yml`）在 push 到 `master` 与 PR 时运行：Rust 单测在 ubuntu / windows / macos 三平台执行，前端单测与 UI 功能测试在 ubuntu 执行。
- 实机回归：debug 构建支持 `PINEA_E2E=<脚本路径>` 的脚本驱动（`js` / `evalq` / `open` / `newtab` / `snapshot` / `summary` / `pageeval` / `tabeval` / `menu` / `pagekey` / `ctxdump` / `fullscreen` / `cold` 等命令），脚本语法见 `src/rust/e2e.rs`。

## 发布

版本号唯一维护在仓库根目录的 `package.json`，构建/发布脚本会把版本同步到
`src/Cargo.toml`、`src/Cargo.lock` 与 `package-lock.json`。

发布工作流位于本仓库 `.github/workflows/release.yml`：在源码仓库内构建，最后把 Release 与产物发布到
公开的官网仓库 [`zhangjh/pinea-site`](https://github.com/zhangjh/pinea-site) 的 Releases。需要在本仓库配置
Secret `PINEA_SITE_TOKEN`（对 `zhangjh/pinea-site` 有写权限的 GitHub token）。

1. 修改根目录 `package.json` 的 `version` 并提交。
2. 在仓库根目录运行 `npm run release`。
   - 若提示版本同步产生的派生文件未提交，提交后重新运行即可。
3. 输入多行 release notes，按 `Ctrl+D` 结束（Windows / macOS / Linux 统一）。
4. 脚本创建 annotated tag `v<version>` 并推送，触发本仓库的 Release 工作流：
   - Windows：release 构建产物 `pinea.exe`
   - macOS：release 构建产物 `pinea`
   - 在工作流中构建完成后，于 pinea-site 创建/更新 GitHub Release（tag 为 `v<version>`）并上传产物
   - 注：Windows 产物为裸 `pinea.exe`（不提供 NSIS 安装器）、macOS 为 `.dmg`、Linux 为 `.tar.gz`；未签名/未公证，口径见 `docs/design.md` §17

需要重新构建已发布的版本时，可在 GitHub Actions 中手动运行本仓库的 Release 工作流并填入对应 tag。

覆盖已有版本重新发布：`npm run release:update`（把本地 tag 移动到当前提交并强制推送；工作流会更新 pinea-site 中已有的 Release 并替换同名产物）。等价于脚本参数 `-u`：bash/zsh 下也可写 `npm run release -- -u`，但 `--` 的参数转发在不同终端 / npm 组合下并不可靠，优先使用不依赖参数转发的 `npm run release:update`。

状态：当前版本 v1.1.1。桌面壳为 tao + wry + muda 自建薄壳（Tauri 已移除，见 docs/migration-wry.md）；Windows 与 macOS 均已实机验证（macOS 基础浏览体验人工对标见 docs/mac-bench-checklist.md，双平台资源基准见 docs/resource-bench-report.md）。AI 相关功能（P1-1 通道与配置浮层、P1-3 页面理解最小版、P1-2 任务代理最小闭环）已完成开发但尚未随正式版本发布。
