# 广告与追踪拦截验证指南（P2-2）

> 适用分支：`feat/adblock-stage1`（第一阶段脚本守卫 + 第二阶段规则缓存与原生拦截）。
> 适用平台：macOS、Windows；自动化端到端脚本仅支持 macOS。
> 最后验证：2026-12-26，macOS 实机全链路通过（见 §2.2 输出）。

## 1. 验证分层

| 层 | 实现 | 验证点 | 失效表现 |
|---|---|---|---|
| 设置与注入 | `adblock_guard` 开关 + 放行站点 → `TabSpec.adblock_js` | 新标签注入 / 放行名单跳过 | 页面无 `window.__qzAdblock` |
| 脚本守卫 | document-start JS + CSS（`src/rust/adblock.rs`） | fetch/XHR/beacon 拒发、广告位隐藏、Cookie 横幅自动处理 | `__qzAdblock.blocked` 不涨、广告位仍显示 |
| 规则缓存 | 后台下载 EasyList / EasyPrivacy（7 天刷新） | 缓存存在、大小正常、被解析进规则集 | 只有种子名单生效，误判覆盖不足 |
| 原生拦截（macOS） | `WKContentRuleList`（`webview.rs`） | 终端出现 `compiled` 日志、资源请求被拦 | 日志 `compile failed` 或该行缺失 |
| 原生拦截（Windows） | WebView2 `WebResourceRequested` 合成 403 | DevTools Network 见 `403 Blocked by Pinea` | 请求正常外发 |

数据目录：

- macOS：`~/Library/Application Support/cn.zhangjh.pinea/adblock/{easylist,easyprivacy}.txt`
- Windows：`%APPDATA%\cn.zhangjh.pinea\adblock\{easylist,easyprivacy}.txt`
- 规则列表由启动时的 `refresh_rules_in_background` 后台下载；新规则**下次启动**生效。
- 缓存校验：文件需大于 50KB 且含 `Adblock` 头，否则视为无效。首次启动后如规则尚未下载完，先重启一次再验证。

## 2. 自动化验证

### 2.1 Rust 单测

```bash
cargo test --manifest-path src/Cargo.toml --lib adblock --offline
```

期望 7 项通过，覆盖主机后缀匹配、放行名单、守卫开关、规则解析、例外优先级、`url-filter` 不含 WebKit 不支持的 `|` 交替。

### 2.2 macOS 端到端（推荐）

先构建 debug 版本并确保已启动过一次松针以下载规则缓存：

```bash
cargo build --manifest-path src/Cargo.toml
python3 scripts/verify-adblock.py
```

脚本行为：

- 在 `/tmp` 下建隔离 HOME 启动 `src/target/debug/pinea`，不读写真实数据目录；从真实目录复制规则缓存。
- 只向隔离缓存追加测试规则 `||127.0.0.2^`（真实缓存不动）。
- 本地 HTTP 页面含：`fetch('https://doubleclick.net/...')`、`.ad-banner` 广告位、Cookie 横幅 + Reject 按钮，以及两个 `<link rel=stylesheet>`——`127.0.0.1:8765/ok.css`（对照）与 `127.0.0.2:8765/ad.css`（测试）。`<link>` 不受脚本守卫处理，命中即证明原生规则生效。
- 通过 `PINEA_E2E` 开两个标签：第一个标签创建时触发规则异步编译，等待 6 秒后在同一个标签内导航到测试页（验证编译完成后给**已有标签**补挂）；再新开第二个标签（验证编译完成后新建标签）。
- 两个阶段均断言 8 项：脚本守卫、fetch 拒绝、cosmetic 隐藏、CSS 注入、Cookie 横幅、对照资源加载、原生拦截、被拦资源未入 resource 列表；加编译成功共 17 项。

期望输出关键行：

```text
pinea: adblock content rule list compiled (22161401 bytes)
E2E_TABEVAL "{\"guard\":true,\"blocked\":2,\"fetch\":\"Blocked by Pinea adblock\",\"adboxDisplay\":\"none\",\"cssInjected\":true,\"okLoad\":1,\"adLoad\":0,\"adErr\":1,\"rej\":1,...}"
E2E_TABEVAL "{\"guard\":true,...同类结果...}"
=== 判定 ===
PASS  规则列表编译成功
PASS  编译前已创建的首标签（补挂）：脚本守卫已注入
...（该阶段共 8 项）
PASS  编译后新建标签：脚本守卫已注入
...（该阶段共 8 项）
```

说明：编译字节数随规则缓存变化；全量 EasyList + EasyPrivacy 约 22MB，若只有几万字节通常说明缓存未加载（只剩种子名单）。退出码 0 即全部通过。

## 3. 手动验证清单

### 3.1 开关与放行站点

1. 打开 设置 → 广告与追踪拦截，确认默认「开启」。
2. 关闭开关 → **新开标签**访问任意页面，Console 里 `window.__qzAdblock` 应为 `undefined`；重新开启后新标签恢复。
3. 放行站点填写当前域名（每行一个，如 `example.com`）→ **新开标签**访问该站：`window.__qzAdblock` 应为 `undefined`，广告位不再被隐藏；其他站点不受影响。
4. 注意事项：设置改动只对**之后新开的标签**生效；无痕工作区同样启用拦截。

### 3.2 脚本守卫

在目标页面 DevTools Console 执行：

```js
window.__qzAdblock                    // 应为 { blocked: n }
window.__qzAdblock.blocked            // 拦截计数，随广告请求增长
document.getElementById('__qz_adblock_css') !== null   // 应存在
fetch('https://doubleclick.net/x')
  .then(() => 'unexpected: ok')
  .catch(e => e.message)              // 应为 'Blocked by Pinea adblock'
```

页面结构检查：

- 广告位（如 `.ad-banner` / `ins.adsbygoogle`）computed `display` 为 `none`。
- Cookie 横幅出现后：命中「Reject all / 拒绝」类按钮则自动点击；无匹配按钮则整块隐藏。

### 3.3 macOS 原生拦截（WKContentRuleList）

1. 终端启动松针（`npm run dev` 或直接运行 debug 二进制），确认日志：
   ```text
   pinea: adblock content rule list compiled (<字节数> bytes)
   ```
   出现 `adblock content rule list compile failed: ...` 即整表失效，需按错误修 `content_rule_list_json`。
2. 规则列表异步编译；编译完成时会给当时所有已打开且未放行的标签补挂规则列表（含首启标签和启动恢复的标签），此后新开标签也会直接挂载。注意：补挂前页面已加载的资源不会回溯拦截，补挂后刷新或重新导航即可生效。
3. 在新标签打开含广告的页面，DevTools Console 检查：
   ```js
   performance.getEntriesByType('resource')
     .filter(e => /doubleclick|googlesyndication|google-analytics/.test(e.name))
   ```
   应为空；对应 `<img>` / `<script>` 请求消失。也可用 Network 面板观察被拦请求（失败/取消，不发到对端）。
4. 原生规则只拦子资源，不拦顶层文档导航；同站（与页面同 host 或子域）请求不会拦。

### 3.4 Windows 原生拦截（WebView2）

Windows 节点验证（本次未在 Windows 实机执行）：

1. 终端启动 debug 版松针；Windows 端无 `compiled` 日志，规则在首次标签创建时同步读取。
2. 打开含广告页面，DevTools → Network：命中规则的请求响应状态为 `403`，响应头 `Blocked by Pinea`。
3. Console 同样检查 `window.__qzAdblock`、`__qz_adblock_css`、广告位隐藏与 Cookie 横幅处理。
4. 检查放行站点与关闭开关后请求恢复正常（403 消失）。

### 3.5 误杀回归（登录 / 支付 / 视频）

开拦截状态下按 `docs/remaining-tasks.md` P2-2 的 20 站清单逐站验证：

- 登录（≥2 站）、支付/结算（≥2 站）、视频播放（≥2 站）全部可用；
- 其他常用站首屏、滚动、核心交互无异常；
- 一旦误杀：先把站点加入放行站点（立即恢复），再记录被拦 URL/规则并修规则，**不要**直接扩大放行名单了事；
- 每个失败项记录：站点、URL、现象、被拦请求、放行后是否恢复。

## 4. 判定标准

- `cargo test ... adblock` 全部通过；
- `python3 scripts/verify-adblock.py` 退出码 0（9 项全 PASS）；
- 启动日志出现 `compiled` 且无 `compile failed`；
- 手动项：开关、放行站点、脚本守卫、cosmetic、Cookie 横幅、原生拦截（对应平台）全部符合预期；
- 误杀回归清单无阻断登录/支付/视频的问题。

## 5. 常见问题排查

| 现象 | 可能原因 | 处理 |
|---|---|---|
| 页面无 `window.__qzAdblock` | 开关关闭 / 当前站点在放行名单 / 标签是改设置前开的 / 无痕误判 | 确认设置，新开标签再测 |
| 有守卫但无 `compiled` 日志 | 未从终端启动看不到 stderr；或还没创建任何标签；或规则编译失败 | 终端启动并开一个标签；搜 `compile failed` |
| `compiled` 字节数很小 | 规则缓存缺失或校验失败，只剩种子名单 | 检查缓存文件大小与 `Adblock` 头；重启后再看 |
| 日志已编译但原生拦截无效 | 补挂前该页已加载的资源不会回溯拦截；请求是顶层导航或同站；测试主机为无点单标签（规则解析会跳过） | 刷新页面或重新导航；用跨站子资源验证 |
| 规则更新不生效 | 新规则设计为下次启动生效 | 重启松针 |
| `compile failed: Disjunctions are not supported yet` | `url-filter` 含 WebKit 不支持的正则语法（如 `\|` 交替） | 检查 `host_url_filter`，跑 `cargo test adblock` |
| Windows 拦截请求无 403 | 放行/关闭开关；WebView2 运行时过旧；请求同站被跳过 | 新开标签复测；查设置与 `should_block` 逻辑 |
| 登录 / 支付页面异常 | 规则误杀第三方登录、风控或支付脚本 | 先加放行站点恢复，记录被拦请求后修规则 |

## 6. 已知限制

- 只实现 EasyList/EasyPrivacy 的常用子集：`||host^`、`@@` 例外、`##` generic/站点 cosmetic、部分片段规则；`$domain=`、`first-party`、`~third-party`、regex、scriptlet、`#@#` 等跳过不应用（宁可不拦，不可误杀）。
- macOS 原生层只生成 host 规则与例外；片段规则仅在 Windows `should_block` 中生效，脚本守卫只拦内置种子名单。
- Cookie 横幅处理为启发式（匹配 reject/拒绝类按钮或隐藏整块），不保证覆盖所有站点。
- 无痕工作区照常启用；`window.open` 打开的无尺寸新标签同样受拦截并注入脚本守卫；有尺寸的 OAuth/支付弹窗不注入脚本守卫，Windows 也不走原生拦截，macOS 会随父 webview 配置继承原生规则列表。若遇登录/支付误杀，先把站点加入放行站点。
- 规则缓存 7 天刷新一次，刷新后需重启生效；每次启动会重新编译全量规则列表（未复用 WKContentRuleListStore 磁盘编译缓存），编译完成前仅脚本守卫生效。
