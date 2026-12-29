# 松针 Pinea — Tauri → tao + wry 迁移方案

> 状态：待执行（2026-12-23 定稿）。执行分支建议：`feat/wry-shell`。
> 基线：HEAD `3b95c38`（工作区仅 `package.json` 的 `1.0.2` 版本号改动，非本次引入，不要回退）。

## 1. 背景与硬约束

**为什么迁移**：Tauri 2.13.1 在 `prepare_pending_webview` 中无条件向所有 webview（含远程页面）注入
`isTauri` / `__TAURI_INTERNALS__` / core 脚本 / IPC，且没有配置项可关闭；多 webview 仍是
`unstable` 特性。结果是 `verse.zhangjh.cn` 这类同时发布 Web 版与 Tauri 桌面版的站点在松针里
误判为桌面壳，走桌面代码路径（`plugin:sql` / `create_webview_window`），页面不可用。
vendor 改 Tauri 源码只是临时补丁（升级需重放、拖入整包 crate 含移动端 Kotlin 源码），已回退删除。

**硬约束**（详见 `.workbuddy/memory/MEMORY.md`）：

1. **轻量**：只用系统 WebView（Windows WebView2 / macOS WKWebView），不内置 Chromium → 排除 Electron/CEF/QtWebEngine。
2. **Rust 技术栈**。
3. **引擎层纯净**：远程页面必须是普通网页环境；框架不得向页面注入运行时/全局对象/改变站点对环境的判定。只允许松针自有的浏览器功能脚本。
4. 多标签多 WebView，Windows + macOS 双平台；Windows 需实机 E2E 验证，macOS 无法实机时明确标注。
5. 保留现有用户数据路径（`cn.zhangjh.pinea` 下的 `pinea.db`），不得改目录导致丢历史/会话。
6. 保持现有交互、快捷键、权限提示、无痕、右键菜单、GC、E2E 脚本与测试能力不回归。

**技术选型结论**：去掉 Tauri 层，直接以 `tao`（窗口/事件循环）+ `wry`（webview）+ `muda`（菜单）组薄壳。
已核对 wry 0.58.2 源码：仅当显式 `with_ipc_handler` 时注入 `window.ipc`，仅显式 `with_initialization_script` 时注入脚本，
默认零注入。目标是把远程页 WebView 做到「零框架注入、无 IPC 通道」。

## 2. 现状基线（HEAD `3b95c38`）

`src/rust/` 约 8.4k 行：`browser.rs` 4571 / `db.rs` 872 / `gc.rs` 720 / `perm.rs` 638 / `lib.rs` 642 /
`inject.rs` 438 / `ctxmenu.rs` 245 / `shortcuts.rs` 226 / `e2e.rs` 168 / `main.rs` 5；
`src/ui/`：`app.js` 2915 / `app.css` 1689 / `shortcuts.js` 78 / `index.html` 24。
`tests/`：Playwright UI（`tests/ui/*.spec.js`，90 例，helpers 里 mock `window.__TAURI__`）+ Node 单测（19 例）。
Cargo 测试约 34 例。

### 2.1 Tauri 依赖面清单（迁移时逐项对照）

| 面 | 现状 | 位置 |
|---|---|---|
| 窗口配置 | 1440×900，min 1040×660，maximized，center；macOS `titleBarStyle: Overlay` + `hiddenTitle`；Windows `decorations:false, shadow:true`；`dragDropEnabled:false`；`browserAcceleratorKeys:false`（原 `additionalBrowserArgs`/`WIN_BROWSER_ARGS` 已于 2026-12-23 移除，见 design.md 第三方 Cookie 说明） | `tauri.conf.json`、`tauri.windows.conf.json`、`browser.rs` |
| 外壳页面 | 单窗口 `main` 的 webview `main`，`frontendDist=../ui`；CSP 见 `tauri.conf.json`；`withGlobalTauri:true` | `tauri.conf.json`、`src/ui/index.html` |
| UI ↔ Rust 通道 | `src/ui/app.js` 第 2–3 行：`window.__TAURI__.core.invoke` / `window.__TAURI__.event.listen`（仅此两处耦合） | `src/ui/app.js`、`tests/ui/helpers.js` 的 mock |
| 命令 | 49 个 `#[tauri::command]`，注册于 `lib.rs` `.invoke_handler`（`browser::*` 45、`perm::answer_permission`、`menu_action`、`window_ctl`） | `lib.rs` ~589–639 |
| 事件（Rust→壳） | `state-changed`、`budget`、`ui-command`、`fullscreen-changed`、`toast`、`permission-request`、`permission-cancelled` | `browser.rs`、`perm.rs`、`gc.rs`、`lib.rs` |
| 标签 webview 创建 | `WebviewBuilder::new(label, WebviewUrl::External(url))` + `window.add_child(builder, pos, size)`；UA 覆盖 `default_user_agent()`（仅 macOS/Linux；Windows 用 WebView2 原生 UA，保持与 Client Hints 版本一致，另经 CDP 去掉 Client Hints 的 `Microsoft Edge WebView2` 品牌，见 design.md §6；带尺寸弹窗同口径）；Windows 走 wry 默认浏览器参数（不再传 `additional_browser_args`）；macOS `make_mac_config`（`_setMediaCaptureEnabled`、无痕 `WKWebsiteDataStore`，经 `INCOGNITO_STORE` 保活）；无痕走 InPrivate/非持久存储 | `browser.rs` `create_webview` ~938、`make_mac_config` ~896、`default_user_agent` ~170 |
| 标签 webview 回调 | `on_page_load`(Started/Finished)、`on_navigation`（拦截 `pinea-bridge://`：`key`/`ctx`/`perm`/`geo` 等，Linux 兜底）、`on_document_title_changed`、`on_new_window`（`pinea-bridge://` 经 `route_tab_bridge` 分发后 Deny；带尺寸交 `popups::open` 自建弹窗 webview 以 `Create` 返回，其余 Deny + 自开标签）、`on_download`（Requested 改写 `destination` 路径 / Finished 记历史）、`on_permission_request`（camera/mic/geo 按 `perm::has_grant`，其余 Deny） | 同上 `.on_*` 段 |
| 弹窗窗口 | 带尺寸 `window.open`（OAuth/SSO）：tao 独立窗口 + 弹窗 webview（`NewWindowResponse::Create`，Windows `with_environment` 共享 opener 环境并在交还前同步 CDP 覆盖 Client Hints，macOS 共享 opener `configuration` + 桌面 Safari UA）；弹窗注册表为主线程 thread_local（不持久化、不列标签），标题随页面更新；`window.close()` 走注入的 `POPUP_CLOSE_JS` → `pinea-bridge://popup-close`（独立 token）→ 主线程 drop webview 再 drop 窗口；事件循环按 `WindowId` 区分主窗口与弹窗（`CloseRequested`/`Destroyed`/`Resized`） | `shell/webview.rs` `popups`、`shell/mod.rs`、`inject.rs` `POPUP_CLOSE_JS` |
| 标签管理 | `Core.tabs: HashMap<tab_id, Runtime>`（label/url_idx/zoom/key_token/incognito…）；`window.get_webview(label)` 取句柄；关闭/冷存/归档/无痕清理处 `wv.close()`（约 10 处）；缩放 `wv.set_zoom`；`eval` / `eval_with_callback`（GC 探针 350ms 超时、页内查找 700ms、E2E）；`print`；`open_devtools` | `browser.rs`、`gc.rs` |
| 平台原生 webview 钩子 | `wv.with_webview(...)`：macOS `WKWebView` 的 `_inspector`（show/detach/showConsole）与 `reloadFromOrigin`；Windows WebView2 缩放 nudge / InPrivate controller 注意点 | `lib.rs` `show_devtools` ~183、`browser.rs` `reload_hard_internal` ~2458、`zoom_internal` ~2484 |
| 窗口控制 | `window_ctl`（drag/minimize/toggle_maximize/close/toggle_fullscreen）；Windows `is_zoomed`/`restore_for_drag`（Win32 `IsZoomed`/`SetWindowPos` 等，靠 `window.hwnd()`）；`apply_shell_zoom`（`set_min_size`/`set_zoom`）；`apply_layout`；`WindowEvent::Resized` 挂钩 | `lib.rs`、`browser.rs` 头部、`tauri.windows.conf.json` |
| 菜单 | macOS 应用菜单（`MenuBuilder`/`MenuItemBuilder`/`SubmenuBuilder`，含 `tab_1..9` 等 accelerator）→ `on_menu_event` → `handle_menu`；页面右键菜单 `ctxmenu.rs`（`ContextMenu`/弹窗，`pctx:*` 动作） | `lib.rs` `build_menu`/`handle_menu`、`ctxmenu.rs` |
| 快捷键 | macOS 本地 `NSEvent` monitor（`block2`/`objc2-app-kit`）→ `handle_key` → 菜单动作；Windows/Linux 走 `src/ui/shortcuts.js` + `pinea-bridge://key` | `shortcuts.rs`、`src/ui/shortcuts.js` |
| 权限/定位 | `perm.rs`（macOS CoreLocation delegate；页面桥 `perm`/`geo`；`answer_permission` 命令）；浏览器 `with_permission_handler` | `perm.rs` |
| 后台线程 | `std::thread::spawn`（GC 4s tick、缩放延迟重放、拖拽恢复）；`app.run_on_main_thread` 15 处；`tauri::async_runtime::spawn*` 2 处 | 各模块 |
| E2E 驱动 | `PINEA_E2E=<script>`（debug 构建）：`js` `evalq` `open` `newtab` `snapshot` `summary` `pageeval` `tabeval` `menu` `pagekey` `ctxdump` `fullscreen` `cold` | `e2e.rs`、`lib.rs` setup 调 `e2e::maybe_spawn` |
| 构建/打包/脚本 | `Cargo.toml`：`tauri`（unstable/webview-data-url/devtools）、`tauri-build`；`build.rs`；`capabilities/default.json`；`gen/schemas`；`package.json`：`@tauri-apps/cli`、`dev/build/build:debug` 走 `tauri`；`scripts/collect-installers.mjs`、`scripts/sync-version.mjs` 引用 tauri 产物 | 见文件 |

### 2.2 必须保留的浏览器行为（非 Tauri 特性）

- **弹窗 `window.close()` 自关**（GitHub OAuth 回调页等 `window.open`/`create_webview_window` 打开的标签）：
  原 Tauri 时期 wry 会把 WebView2 `WindowCloseRequested` 绑到 `DestroyWindow(hwnd)` 造成残影标签，
  因此做了「仅 script_opened 标签注入 `window.close` shim → 跳 `pinea-bridge://close?d=...` → 校验
  per-webview token + script_opened → 主线程走正常关闭标签路径」的方案，已实测可用。**本次回退随 Tauri 补丁一起删除了；
  迁移到 wry 壳后必须重新实现同一语义**（wry 直接持有时关闭 webview = drop `WebView`，同样不能让页面绕过标签模型自毁）：
  - 仅由 `window.open` / 新窗口请求产生的标签标记 `script_opened`；只给这类标签注入 shim；
  - shim 主帧守卫（iframe 不可关顶层）；token 放 IIFE 闭包变量，不出现在 `window.close.toString()`；
  - 校验 token + `script_opened` 后在主线程调用正常关标签路径；
  - 新窗口打开必须 `force_new`（不复用已有标签）；
  - 普通标签不注入 shim。
- **带尺寸弹窗（OAuth/SSO）走原生弹窗**（2026-12-23 补）：`window.open(url, name, "width=...,height=...")`
  （`NewWindowFeatures.size` 有值）返回 `NewWindowResponse::Allow`，由 wry/引擎创建真正的弹出窗口，
  保留 `window.opener` / `postMessage` / 原生 `window.close()`；无尺寸 features 的 `window.open` /
  `target=_blank` 仍按上一条转为松针新标签。原因：并成标签会丢失 opener，Google Identity Services
  报 `Failed to open popup window ... Maybe blocked by the browser?`，OAuth 回调页白屏。

## 3. 目标架构

### 3.1 依赖

- 新增直接依赖：`wry = "0.58"`、`tao = "0.38"`、`muda = "0.22"`（与现 `Cargo.lock` 中 Tauri 传递依赖同版本，尽量不升级大版本）。
- 保留：`serde`、`serde_json`、`url`、`rusqlite`、`uuid`、`sysinfo`、`tokio(rt)`、平台依赖（`objc2*`、`windows-sys`、`block2`）。
- 移除：`tauri`、`tauri-build`；`package.json` 的 `@tauri-apps/cli` 与相关脚本；`capabilities/`、`tauri.conf*.json`、`build.rs`（若打包需要资源/图标再以他法处理）。

### 3.2 模块划分（新增 `src/rust/shell/`）

- `shell/mod.rs`：`EventLoop<UserEvent>` 启动、`Shell` 句柄（`Clone + Send + Sync`）、`MainState`（主线程独占：`tao::Window`、`HashMap<label, wry::WebView>`、菜单对象等）、`AppState`（`Arc` 共享，沿用现有 `Core`/DB 模型）。
- `shell/window.rs`：tao 窗口创建（复刻 §2.1 窗口配置与 macOS/Windows 扩展）、尺寸/最大化/全屏/拖拽/关闭、内置 `WindowEvent`（Resized→`apply_layout` 等）、`window_ctl` 后端、Windows `is_zoomed`/`restore_for_drag` 迁移（仍在主线程调用 Win32）。
- `shell/webview.rs`：外壳 webview 与标签子 webview（`WebViewBuilder::new()...build_as_child(&window)`）、`set_bounds`/`set_visible`/`zoom`/`evaluate_script(_with_callback)`/`load_url`/`reload`/`print`/`open_devtools`；无痕/UA/Windows 参数/macOS 配置；raw handle（`WebViewExtMacOS::webview()`、`WebViewExtWindows::controller()/webview()`）；webview 只允许主线程 drop。
- `shell/ipc.rs`：仅外壳 webview 挂 `with_ipc_handler`；注入 `window.__PINEA__` init script；命令分发 49 项；结果/事件回推（`__PINEA__._resolve/_reject/_emit`）。
- `shell/assets.rs`：`with_custom_protocol("pinea", ...)` 内嵌 `src/ui/` 四文件（`include_str!`），MIME 正确，路径白名单，CSP 响应头/策略；平台 URL：Windows 为 `http://pinea.localhost/index.html`，macOS 为 `pinea://localhost/index.html`（wry 文档行为）。
- `shell/menu.rs`：muda 应用菜单（macOS，复刻 `build_menu`，accelerator 与 `tab_N`）与页面右键菜单（复刻 `ctxmenu.rs`，`pctx:*` 动作经 `handle_menu`）；菜单事件在事件循环中消费（`MenuEvent` receiver）。
- `shell/runtime.rs`：静态 tokio runtime（`spawn`/`spawn_blocking` 替代）+ 主线程调度助手。

### 3.3 线程模型（必须遵守，防死锁）

1. **tao 窗口与 wry webview 只在主线程创建/修改/销毁**。`wry::WebView` 放入 `MainState` 的 map，不放进 Send 句柄。
2. `Shell` 句柄持 `EventLoopProxy<UserEvent>` + `Arc<AppState>`：
   - `run_on_main(f)`：把 `Box<dyn FnOnce(&mut MainState) + Send>` 投递到事件循环后执行（对应现 `app.run_on_main_thread`）。
   - `run_on_main_sync(f)`：同上传 `mpsc` 拿返回值（仅用于必须在主线程读的值，如窗口尺寸/最大化状态）；主线程调用时直接执行或断言失败，避免自锁。优先用缓存状态（Resized 事件更新尺寸）消除同步等待。
   - `create_webview(label, ...)`、`eval(label, js)`、`close_webview(label)`、`set_bounds`、`set_zoom`、`emit(event, payload)` 等全部走该调度。
3. **阻塞/业务逻辑不进主线程**：IPC 收到命令后交 tokio blocking 线程执行（现 `async fn` 命令改同步函数在 worker 上跑）；DB 锁语义沿用 `AppState` 的 `Mutex<Core>`。
4. 命令处理函数签名：`fn xxx(shell: &Shell, args...) -> Result<T, String>`；如需 `async`（`find_in_page` 等），内部用 runtime 的 `block_on`/channel，保留现有超时语义（350ms / 700ms）。
5. 主线程闭包内不得再 `run_on_main_sync` 等自己；销毁 webview 时先从 map 移除再 `drop`（主线程内）。
6. 线程 ID 记录：启动时保存主线程 `ThreadId`，供调度助手断言/直通。

### 3.4 IPC 与事件协议

- 外壳 init script 仅注入外壳 webview：
  ```js
  window.__PINEA__ = { invoke(cmd,args), listen(name,cb), _resolve(id,ok,val), _reject(id,err), _emit(name,payload) };
  ```
  底层 `window.ipc.postMessage(JSON.stringify({id, cmd, args}))`。
- Rust 侧：`with_ipc_handler` 收到字符串 → 解析 `{id, cmd, args}` → 投递 worker 执行对应命令（匹配 49 个命令名与参数结构保持不变）→ 完成时主线程 `eval` 调用 `__PINEA__._resolve(id, result)` / `_reject(id, error)`。
- 事件：Rust `shell.emit(name, payload)` → 外壳 webview `__PINEA__._emit(name, payload)`；UI 侧 `listen(name, cb)` 与现 `@tauri-apps/api` 行为一致（回调收 `{payload}`）。
- UI 改动：`src/ui/app.js` 第 2–3 行改为 `const { invoke, listen } = window.__PINEA__;`；`tests/ui/helpers.js` mock 改为 `window.__PINEA__`（保持 `invoke`/`listen` 形状不变）。
- 远程标签页 webview **不挂** `with_ipc_handler`，因此其 `window.ipc` / `window.__PINEA__` 均不存在；无需 ACL/capabilities。

### 3.5 远程页面注入政策（硬验收）

- 标签 webview 只允许：UA（macOS/Linux）、Windows 启动参数、`browser_accelerator_keys(false)`、松针自有功能脚本（`PROBE_JS`/`PERM_JS`/`BRIDGE_JS`/`KEYS_JS`，以及仅 `script_opened` 标签的弹窗关闭 shim）、wry 回调。
- 禁止出现：`window.__TAURI__`、`window.__TAURI_INTERNALS__`、`isTauri`、`window.ipc`、`window.__PINEA__`、任何 Tauri/native 名称。
- 断言（E2E/人工）：远程标签执行 `JSON.stringify({a:typeof window.__TAURI__,b:typeof window.__TAURI_INTERNALS__,c:typeof window.isTauri,d:'ipc' in window,e:typeof window.__PINEA__,qz:typeof window.__qz})`
  期望 `a/b/c/e=undefined`、`d=false`、`qz=object`；外壳页执行 `typeof window.__PINEA__ === 'object'`、`typeof window.__TAURI__ === 'undefined'`。

### 3.6 资产与 CSP

- 仅服务 `index.html`、`app.js`、`app.css`、`shortcuts.js`（内嵌二进制）；未知路径 404；给文档响应加 CSP：
  `default-src 'self'; img-src 'self' data: https: http:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'`（去掉原 `connect-src ipc: http://ipc.localhost`；按需加 `connect-src 'self'`）。
- 相对路径资源在 `http://pinea.localhost/` 与 `pinea://localhost/` 下均可解析；核对 `src/ui/app.js` 无硬编码 origin 依赖。

### 3.7 平台适配清单

- **Windows**：tao `with_decorations(false)` + 阴影（对应 `decorations:false, shadow:true`）；`WebViewBuilderExtWindows::with_browser_accelerator_keys(false)`（不使用自定义 `additional_browser_args`）；`window.hwnd()` 供 `is_zoomed`/`restore_for_drag`；`zoom_internal` 的取消导航后 zoom 重放逻辑保留；WebView2 InPrivate 行为无回归。
- **macOS**：tao `with_titlebar_transparent(true)`、`with_title_hidden(true)`（对应 Overlay/hiddenTitle；交互如流量灯 insets 需要时用 `wry::WebViewExtMacOS::set_traffic_light_inset`，保持现有 UI padding 对齐）；`WebViewBuilderExtMacos::with_webview_configuration` 复刻 `make_mac_config`（`_setMediaCaptureEnabled`、无痕 `WKWebsiteDataStore`、`INCOGNITO_STORE` 保活）；muda 应用菜单与 accelerator；`shortcuts.rs` NSEvent monitor 仅换句柄类型；`show_devtools` 的 `_inspector` show/detach/showConsole 与 `reload_hard_internal` 的 `reloadFromOrigin` 改用 `WebViewExtMacOS::webview()` 拿 WKWebView。
- **应用数据目录**：保持与 Tauri 相同路径（Windows `%APPDATA%\cn.zhangjh.pinea`；macOS `~/Library/Application Support/cn.zhangjh.pinea`）。启动自检 `pinea.db` 是否存在；如发现实际路径差异，提供一次性迁移/兼容读取，不得新建空库覆盖。
- **打包/发布**：去掉 `tauri build` 后安装包（NSIS/dmg）、图标/Info.plist、签名/公证流水线需重建。阶段 4 先保证 `cargo build --release` 可运行 + `cargo run` 可开发；打包脚本（`scripts/release.mjs`、`collect-installers.mjs`、`sync-version.mjs`、`package.json` scripts）单列改造/降级说明，不得留悬空命令。

## 4. Tauri → wry/tao 映射速查

| 现在 | 迁移后 |
|---|---|
| `tauri::Builder::default().setup(...).invoke_handler(...).run(...)` | `tao::event_loop::EventLoop` + 自建 `Shell` 初始化与命令表 |
| `WebviewUrl::App(../ui)` / `tauri://localhost` | `with_custom_protocol("pinea")`（Windows `http://pinea.localhost/`，macOS `pinea://localhost/`） |
| `window.add_child(WebviewBuilder, pos, size)` | `WebViewBuilder::new()...with_bounds(Rect{...}).build_as_child(&window)`（bounds 用 `wry::dpi::Logical*` 换算） |
| `WebviewBuilder::on_page_load / on_navigation / on_document_title_changed / on_new_window / on_download / on_permission_request` | wry `with_on_page_load_handler` / `with_navigation_handler` / `with_document_title_changed_handler` / `with_new_window_req_handler` / `with_download_started_handler`+`with_download_completed_handler` / `with_permission_handler`（核对回调签名与返回值，行为逐条等价） |
| `wv.eval` / `wv.eval_with_callback` | `WebView::evaluate_script` / `evaluate_script_with_callback`（核对回调载荷格式，保持 JSON 二次解析逻辑一致） |
| `wv.set_zoom` / `wv.url()` / `wv.reload()` / `wv.print()` / `wv.open_devtools()` | `zoom` / `url` / `reload` / `print` / `open_devtools` |
| `wv.close()` | 主线程从 map 移除并 drop `WebView`（wry Drop：WebView2 `controller.Close()`；macOS `removeFromSuperview`） |
| `wv.with_webview(|pw| ...)` | `WebViewExtMacOS::webview()`（WKWebView）/ `WebViewExtWindows::{controller,webview}()` |
| `app.emit(event, payload)` | `shell.emit(event, payload)` → `__PINEA__._emit` |
| `app.state::<AppState>()` | `shell.state()`（`Arc<Mutex<AppState>>` 语义等价） |
| `app.run_on_main_thread(f)` | `shell.run_on_main(f)`（必要时 `run_on_main_sync`） |
| `tauri::async_runtime::spawn / spawn_blocking` | `shell::runtime::{spawn, spawn_blocking}`（静态 tokio `rt`） |
| `tauri::menu`（`MenuBuilder`…）+ `on_menu_event` | `muda` Menu/MenuItem/Submenu/PredefinedMenuItem；事件在主循环中接收 |
| `ContextMenu`（`ctxmenu.rs`） | muda 弹出菜单（hwnd / NSWindow 平台入口），`pctx:*` 动作与 `handle_menu` 不变 |
| `window.start_dragging/minimize/maximize/unmaximize/close/set_min_size` | tao `drag_window/set_minimized/set_maximized/set_fullscreen/set_min_inner_size`；关闭走退出流程（核对 tao 关闭语义） |
| `tauri.conf.json` 窗口参数 | `tao::window::WindowBuilder`（+ macOS/Windows 扩展）+ 手写居中 |
| `app.path().app_data_dir()` | 自写 `app_data_dir()`（按 §3.7 固定路径） |
| `#[tauri::command]` + `generate_handler!` | `shell/ipc.rs` 命令名 `match` 分发（49 项）；命令函数去掉宏，第一参改 `&Shell` |
| `tauri::generate_context!()` / `tauri-build` / `capabilities/` | 全部删除 |

## 5. 分阶段任务

> 说明：Tauri 类型贯穿全仓，难以「新旧双轨并存」。按逻辑阶段推进，但代码在同一条 `feat/wry-shell` 分支上
> 逐步替换模块；每个阶段结束 `cargo check` 必须通过，可运行验证的节点见各阶段验收。

### Phase 0 — 准备
- 建分支 `feat/wry-shell`；确认基线：`npm test`、`npm run test:rust`、`npm run check`、`cargo build --features tauri/custom-protocol`（旧壳基线，留档）。
- 记录改前行为基线：截图/交互清单（窗口控制、菜单、右键、快捷键、无痕、权限提示、GC budget、E2E 脚本输出）。

### Phase 1 — 新壳骨架与外壳页面
- `Cargo.toml` 加 `wry/tao/muda`；新增 `shell/` 模块（mod/window/webview/ipc/assets/runtime）。
- `lib.rs` 入口改为启动 tao 事件循环；创建主窗口（§2.1 配置保真）；创建外壳 webview 加载 `pinea://` 资产；注入 `__PINEA__`；IPC 先打通 `get_snapshot`。
- `src/ui/app.js` 两行改 `__PINEA__`；`tests/ui/helpers.js` mock 改 `__PINEA__`（跑 Playwright 回归 90 例）。
- 窗口基础：拖拽、最小化、最大化/还原、全屏、关闭、Resized→`apply_layout` 链路、壳缩放。
- 验收：`cargo run` 出现外壳 UI 并能显示 start page/侧栏；`__PINEA__.invoke` 往返成功；窗口按钮可用；Playwright 全绿。

### Phase 2 — 标签 webview 与全部回调
- 标签子 webview 创建/尺寸/显隐/激活/关闭/冷存（含 `make_cold`、归档、无痕清理、GC 探针 `evaluate_script_with_callback`）。
- 迁移全部回调：页面加载、导航拦截 `pinea-bridge://`（key/ctx/perm/geo/close）、标题、新窗口、下载（`prepare_download`/`finish_download`）、权限（`perm::has_grant`）。
- 平台：Windows 仅 `browser_accelerator_keys(false)`（wry 默认浏览器参数）；macOS `with_webview_configuration`（media capture + 无痕 store）；UA；缩放/打印/DevTools/强制刷新（含 mac raw hooks）。
- 重新实现弹窗 `window.close` 浏览器语义（§2.2 五条规则），含 token 校验、主帧守卫、`force_new`。
- 验收：E2E `open/newtab/snapshot/tabeval/pageeval/close/cold` 等可用；打开 `https://verse.zhangjh.cn/` 页面正常、无桌面模式环境、无 `数据库初始化失败`；`window.open` 场景新标签打开且回调页可自关；带尺寸 OAuth 弹窗走原生弹窗（保留 opener，可自关）；权限/下载路径正常。

### Phase 3 — 命令、事件、菜单、快捷键、权限、E2E 全量迁移
- 49 个命令逐项迁移并核对参数/返回 JSON 形状；7 个事件全部走 `shell.emit`。
- macOS `muda` 应用菜单（`build_menu`/`handle_menu` 的所有 id 与 accelerator）；`ctxmenu.rs` 右键菜单（`pctx:*`）；`shortcuts.rs` NSEvent 换型；`window_ctl` 迁入窗口模块；`perm.rs`、`gc.rs` 换 `Shell`。
- `e2e.rs` 重写为 `Shell` 版，**脚本语法与命令集合完全不变**（`js/evalq/open/newtab/snapshot/summary/pageeval/tabeval/menu/pagekey/ctxdump/fullscreen/cold`），`lib.rs` 初始化时 debug 调 `e2e::maybe_spawn`。
- 验收：`cargo test`（必要时更新单测）通过；Windows E2E 脚本回归覆盖：打开页面、切换、缩放、全屏、找到、权限、下载、GC 冷存、无痕、右键菜单、菜单动作。

### Phase 4 — 移除 Tauri 与构建清理
- `Cargo.toml` 删除 `tauri`、`tauri-build`；删除 `build.rs`（或替换为无 Tauri 构建脚本）、`capabilities/default.json`、`gen/`、`tauri.conf.json`、`tauri.windows.conf.json`。
- `package.json`：删 `@tauri-apps/cli`；`dev`/`build`/`build:debug` 定义新流程（先保证 `cargo run` / `cargo build`；安装包脚本按 §3.7 处理并说明）。
- 审计 `scripts/collect-installers.mjs`、`scripts/sync-version.mjs`、`scripts/release.mjs`、`tests/unit/font-tiers.test.mjs` 中 tauri 引用并同步调整。
- 验收：`cargo tree | grep -i tauri` 为空；`cargo build`（debug 与 release）通过；不存在指向已删文件的引用。

### Phase 5 — 全量验证与文档
- 跑 `npm test`（Node 19 + Playwright 90）、`npm run test:rust`、Windows 实机 E2E 全套回归 + 引擎纯净断言（§3.5）。
- 更新 `docs/design.md` §3（替换原「远程页面不注入 Tauri 运行时」补丁描述为 tao+wry 架构与零注入政策）、`README.md` 开发/构建命令；如产生新的平台注意点写入 `.workbuddy/memory/MEMORY.md` 与当日日志。
- 交付说明标注 macOS 实机验证项（窗口外观/菜单/快捷键/无痕/权限；迁移后已在 macOS 实机验收，见 `docs/remaining-tasks.md` P0-3）。

## 6. 验收标准（DoD）

1. **无 Tauri**：`Cargo.toml`/`Cargo.lock`/`package.json` 无 tauri 依赖；`vendor/` 不存在。
2. **引擎层纯净**：远程标签满足 §3.5 断言；`verse.zhangjh.cn` 以普通 Web 方式工作（登录跳转、数据加载、无 `isTauri`/无桌面错误，None of Tauri IPC 存在）；页面行为与 Chrome 一致（引擎自身差异除外）。
3. **功能不回退**：浏览/标签树/工作区/无痕/历史/查找/权限提示/下载/缩放/全屏/快捷键/菜单/GC 预算/冷存/右键菜单/E2E 命令全部可用。
4. **数据兼容**：启动直接读取原 `pinea.db`（同路径），会话与历史不丢。
5. **测试**：`npm test`、`npm run test:rust` 全绿；Windows 实机 E2E 验证通过；macOS 已实机验证（见 `docs/remaining-tasks.md` P0-3）。
6. **文档**：`docs/design.md`、`README.md` 与实际实现一致；工作区无过时 Tauri 配置残留。

## 7. 风险与注意事项

- **线程与生命周期**：wry/tao 对象非 Send，所有 webview 操作与 drop 必须主线程；防止 `run_on_main_sync` 自锁；持久化回调（下载完成、权限）可能在非预期线程触发，统一转调度。
- **wry 回调语义**：各 `with_*` handler 的参数/返回值/线程与 Tauri 包装存在差异（尤其 `evaluate_script_with_callback` 返回格式、`with_new_window_req_handler` 返回值、`with_download_*_handler` 的路径改写时机），逐条对照源码适配；Tauri 过去在 wry 之上做的额外封装（如权限 kind 映射、下载 destination 修正）要自己补。
- **macOS 无法本机实测**：标题栏叠层/流量灯间距、muda 菜单与 NSEvent 快捷键顺序、无痕 WKWebsiteDataStore 清空、权限、DevTools detach 需用户实机确认；代码按现有实现逐行对照移植并加注释说明。
- **打包链路**：去掉 `tauri build` 后，三平台产物由 CI release 工作流 + `scripts/package-macos.mjs` / `package-linux.mjs` 生成；签名口径见 `docs/design.md` §17。
- **无痕隔离**：确认 wry `with_incognito(true)` 与 macOS 自定义 configuration 的配合，不破坏 `INCOGNITO_STORE` 保活与退出清理（`drop_incognito_store`）。
- **`window.close` 弹窗 shim**：是新壳必须重建的已知行为（§2.2），不要因为回退而遗漏；验收覆盖 OAuth 回调自关。
- **不要回退 `package.json` 的 `1.0.2`**：那是迁移前的既有工作区改动，不属于本次代码变更。

## 8. 关键代码索引

- 入口/命令/菜单/窗口控制：`src/rust/lib.rs`（`build_menu`、`handle_menu`、`show_devtools`、`window_ctl`、`run` 的 `generate_handler` 清单）
- webview 创建与回调：`browser.rs` `create_webview`（~938）、`make_mac_config`（~896）、`default_user_agent`（~170）、`bounds_for`（~507）、`apply_layout`、`apply_shell_zoom`、`zoom_internal`、`reload_hard_internal`、`make_cold`（~2238）、`find_in_page`（~4180）
- 权限/定位：`perm.rs`（`answer_permission`、`handle_bridge`、`handle_geo_bridge`、mac CoreLocation）；`inject.rs`（`PROBE_JS`/`PERM_JS`/`BRIDGE_JS`/`KEYS_JS` 及桥协议）
- 右键菜单：`ctxmenu.rs`；快捷键：`shortcuts.rs` + `src/ui/shortcuts.js`；GC：`gc.rs`
- E2E：`src/rust/e2e.rs`；UI 通信点：`src/ui/app.js:2-3`、`tests/ui/helpers.js:407`
- 平台配置：`tauri.conf.json`、`tauri.windows.conf.json`；打包脚本：`scripts/*.mjs`
