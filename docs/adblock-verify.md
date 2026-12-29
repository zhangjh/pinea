# 广告与追踪拦截验证指南（P2-2）

> 适用分支：`feat/adblock-stage1`。
> 适用平台：macOS、Windows；自动化端到端脚本仅支持 macOS。
> 最后验证：2026-12-27 macOS 真机全链路通过（39 项断言全 PASS，含设置变更即时生效与同标签导航回归）；2026-12-28 Windows 实机回归通过（WebView2 拦截、设置即时生效、20 站误杀回归，见 `remaining-tasks.md` 当前跟进 3）。
> 定位：**通用拦截引擎**（对标 Chrome + uBO/uBOL 的规则体系），不含针对单一站点的专用模块。

## 1. 架构分层

| 层 | 实现 | 验证点 | 失效表现 |
|---|---|---|---|
| 设置与注入 | `adblock_guard` 开关 + 放行站点 → `TabSpec.adblock_js` | 新标签注入 / 放行名单跳过 | 页面无 `window.__qzAdblock` |
| 网络引擎 | `adblock-rust`（Brave 同款，`src/rust/adblock.rs`）加载 EasyList / EasyPrivacy / AdGuard Chinese | 广告/追踪 URL 命中规则被拦 | 仅种子名单生效，只拦内置 36 域 |
| 脚本守卫 | document-start 注入 JS + CSS：种子名单、通用/站点 cosmetic、procedural 动作、uBO scriptlet | fetch/XHR 拒发、广告位隐藏、`:has-text` 等隐藏、scriptlet 断链 | `__qzAdblock.blocked` 不涨、广告位仍显示 |
| 规则缓存 | 启动后台下载 3 个列表 + `scriptlets.js`（7 天刷新，校验后原子替换） | 缓存存在、大小正常、被解析进引擎 | 启动日志 `lists=0` |
| 原生拦截（macOS） | `WKContentRuleList` 分块（每块 ≤120k 条，含全部例外），编译结果存 `WKContentRuleListStore` 复用 | 日志 `compiled` 或 `reused`，资源请求被拦 | 日志 `compile failed` 或该行缺失 |
| 原生拦截（Windows） | WebView2 `WebResourceRequested` 按资源类型查引擎，合成 403 | DevTools Network 见 `403 Blocked by Pinea` | 请求正常外发 |

规则列表源：

| 缓存文件 | 来源 |
|---|---|
| `easylist.txt` | `https://easylist-downloads.adblockplus.org/easylist.txt`（首选）；`https://easylist.to/easylist/easylist.txt`（备用） |
| `easyprivacy.txt` | `https://easylist-downloads.adblockplus.org/easyprivacy.txt`（首选）；`https://easylist.to/easylist/easyprivacy.txt`（备用） |
| `adguard-chinese.txt` | `https://filters.adtidy.org/extension/ublock/filters/224.txt`（已含 EasyList China） |
| `scriptlets.js` | uBlock Origin tag 1.46.0 `assets/resources/scriptlets.js`（37 个旧模板格式资源） |

EasyList / EasyPrivacy 的两个官方源内容相同；`easylist.to` 在部分网络下会在响应体读取阶段中断（日志表现为 `io: unexpected end of file`），因此优先从 Adblock Plus 下载域获取，失败时按序回退到 `easylist.to`；日志 `adblock rule download <name> failed` 会列出所有候选源各自的失败原因。

数据目录（启动时由 `refresh_rules_in_background` 后台下载，新规则**下次启动**生效）：

- macOS：`~/Library/Application Support/cn.zhangjh.pinea/adblock/`
- Windows：`%APPDATA%\cn.zhangjh.pinea\adblock\`
- 列表缓存校验：文件 >50KB 且含 `Adblock` 头；`scriptlets.js` 需 >5KB 且含 `/// `；否则视为无效保留旧文件。
- 原生编译缓存：`cb/<hash>.count`（分块数）与 `cb/<hash>-<i>.json`（每块 JSON）。`hash` 为 `pinea-adblock-v3` + 全部列表名与内容 + 资源脚本的 FNV-1a；列表或转换逻辑一变即重编译。
- 首次启动后如列表尚未下载完，先重启一次再验证；`refresh_rules_in_background` 下完后下次启动才加载。

## 2. 自动化验证

### 2.1 Rust 单测

```bash
cargo test --manifest-path src/Cargo.toml --lib adblock --offline
```

期望 6 项通过：

- `host_matching_is_suffix_aware`、`allowlist_matches_subdomains`、`guard_script_respects_toggle_and_allowlist`（种子域名后缀匹配、放行子域、开关与占位符）；
- `generic_selectors_skip_procedural_and_scriptlets`（通用 CSS 选择器提取跳过 procedural/scriptlet/扩展语法）；
- `engine_honours_options_exceptions_and_regex`（`$domain=`、`$third-party`、`@@` 例外、路径片段、regex、顶层 `document` 不拦、`data:` 不拦）；
- `cosmetic_exposes_hide_procedural_and_scriptlet`（hide selectors、`:has-text`+`:style` 动作、注入 scriptlet、站点隔离）。

### 2.2 macOS 端到端（推荐）

先构建 debug 版本并确保已启动过一次松针以下载规则缓存：

```bash
cargo build --manifest-path src/Cargo.toml
python3 scripts/verify-adblock.py
```

脚本行为：

- 在 `/tmp` 建隔离 HOME 启动 `src/target/debug/pinea`，不读写真实数据目录；从真实目录复制 `adblock/` 缓存。
- 只向隔离缓存追加测试规则：`easylist.txt` 加 `||127.0.0.2^`；`adguard-chinese.txt` 加 `127.0.0.1##.qz-site-ad`、`127.0.0.1##.qz-promo:has-text(Sponsored)`、`127.0.0.1##+js(abort-on-property-read, __qzAdRead)`、`127.0.0.1##+js(set-constant, __qzAdConst, 1)`。
- 本地测试页含：`fetch('https://doubleclick.net/...')`、`.ad-banner`、Cookie 横幅 + Reject 按钮、`.qz-site-ad` 站点级广告位、`.qz-promo`（含 "Sponsored content" 文本）、读取 `window.__qzAdRead` / `window.__qzAdConst` 的探测脚本，以及 `127.0.0.1:8765/ok.css`（对照）与 `127.0.0.2:8765/ad.css`（测试）两个 `<link>`（`ad.css` 带 `media="print"` 避免放行测试时阻塞内联脚本；`<link>` 不受脚本守卫处理，命中即证明原生规则生效）。
- 通过 `PINEA_E2E` 开两个标签：第一个标签创建即触发规则异步编译，等待 12 秒后在同一个标签导航到测试页（验证编译完成后给**已有标签**补挂）；再新开第二个标签（验证编译后新建标签）。
- 判定：编译/复用成功 1 项 + 两阶段各 11 项 + 设置即时生效 5 项 + 取消放行后导航 11 项 = 39 项。阶段 11 项：脚本守卫注入、fetch 被拒、通用 cosmetic 隐藏、CSS 注入、Cookie 横幅、站点级 cosmetic 隐藏、procedural `:has-text` 隐藏、scriptlet 注入执行、原生放行对照请求、原生拦截测试请求、被拦资源未进 resource 列表。设置即时生效 5 项：关闭开关当前页恢复广告位、同标签重新开启当前页恢复隐藏、放行当前站当前页恢复、放行后同标签导航不再注入守卫且原生不拦、取消放行当前页重新隐藏；随后同标签导航再跑完整 11 项。

期望关键日志：

```text
pinea: adblock scriptlet resources loaded (37)
pinea: adblock engine ready (lists=3 generic-cosmetic=14420 hash=<hash>)
pinea: adblock content blocker generated (127127 block rules, 2309 exceptions, 2 list(s))
pinea: adblock content rule list <hash>-0 compiled (12551934 bytes)
pinea: adblock content rule list <hash>-1 compiled (138xxxx bytes)
pinea: adblock content rule lists ready (2/2)
```

第二次启动起同一缓存应打印 `adblock content rule list <hash>-0 reused` / `<hash>-1 reused`，不再重复编译。判定行：

```text
=== 判定 ===
PASS  规则列表编译成功
PASS  编译前已创建的首标签（补挂）：<11 项>
PASS  编译后新建标签：<11 项>
PASS  关闭开关后当前页即时停用并恢复广告位
PASS  同一标签重新开启后当前页即时恢复隐藏
PASS  放行当前站后当前页即时恢复广告位
PASS  放行后同标签导航不再注入守卫且原生规则不同步拦截
PASS  取消放行后当前页即时恢复隐藏
PASS  取消放行后同标签导航恢复完整拦截：<11 项>
```

说明：规则条数与字节数随列表更新变化；若日志 `lists=0` 或只有种子名单，说明缓存缺失/校验失败。退出码 0 即全部通过。

## 3. 手动验证清单

### 3.1 开关与放行站点

1. 打开 设置 → 广告与追踪拦截，确认默认「开启」。
2. 关闭开关：已打开标签的当前页面立即停用（Console 里 `window.__qzAdblock` 变为 `undefined`，被隐藏的广告位/弹窗恢复，网络请求不再被拦），**无需刷新或新开标签**；重新开启后同一标签立即恢复隐藏与拦截。
3. 放行站点填写当前域名（每行一个，如 `example.com`）：当前标签立即恢复显示；之后该标签及其他已开标签导航到该站也不再注入守卫；其他站点不受影响。从放行名单移除后，当前页立即重新隐藏，后续导航恢复拦截。
4. 设置变更会更新所有已开标签的守卫脚本快照（供后续导航使用）并同步调整当前文档；无痕工作区同样启用拦截。已执行过的 scriptlet（如 `abort-on-property-read`）不会在停用后撤销其副作用，刷新页面即可恢复。

### 3.2 脚本守卫与 cosmetic / manual

DevTools Console：

```js
window.__qzAdblock                    // { blocked: n, procedural: n }
document.getElementById('__qz_adblock_css') !== null   // 应存在
fetch('https://doubleclick.net/x')
  .then(() => 'unexpected: ok')
  .catch(e => e.message)              // 'Blocked by Pinea adblock'
```

- 广告位（如 `.ad-banner` / `ins.adsbygoogle`）computed `display` 为 `none`；
- 含 `:has-text(Sponsored)` 等 procedural 规则的推广位被隐藏，`__qzAdblock.procedural` 随之增长；
- Cookie 横幅出现后：命中「Reject all / 拒绝」类按钮自动点击；无匹配按钮则整块隐藏；
- scriptlet：在 uBO 规则命中的站点（如搜索广告站）Console 中应看不到广告加载器初始化，或目标变量已被 `set-constant` / `abort-on-property-read` 处理。

### 3.3 macOS 原生拦截（WKContentRuleList）

1. 终端启动（`npm run dev` 或 debug 二进制），确认日志出现 `compiled` 或 `reused`；若 `compile failed` 则整块失效，错误信息含具体原因。
2. 规则列表异步编译；编译完成时给当时所有已打开且未放行的标签补挂列表（含首启标签与恢复标签），此后新开标签直接挂载。补挂前已加载的资源不回溯拦截，刷新或重新导航即可。
3. 新标签打开含广告页面，Console 检查：
   ```js
   performance.getEntriesByType('resource')
     .filter(e => /doubleclick|googlesyndication|google-analytics/.test(e.name))
   ```
   应为空；Network 面板见对应请求被取消/失败、未发到对端。
4. 原生规则只拦子资源，不拦顶层文档；也不含 cosmetic（`css-display-none`）——cosmetic 全部由页面脚本注入，避免 `#@#` 例外转成「其他站点全隐藏」的误杀。

### 3.4 Windows 原生拦截（WebView2）

Windows 实机验证（2026-12-28 已通过；以下步骤保留作回归）：

1. 终端启动 debug 版松针；无 `compiled` 日志，请求拦截在首次标签创建时同步读缓存解析。
2. 打开含广告页面，DevTools → Network：命中请求返回 `403`，响应头 `Blocked by Pinea`。`document` 类型（顶层导航）永不拦截；`image/media/font/script/stylesheet/xhr|fetch/websocket/other` 分别对应引擎请求类型；`$domain=`/`$third-party` 用页面顶层 URL 判定（随 `on_page_load(Started)` 更新）。
3. Console 同样检查 `window.__qzAdblock`、`__qz_adblock_css`、广告位隐藏与 Cookie 横幅。
4. 关闭开关或放行站点后，403 消失。

### 3.5 误杀回归（登录 / 支付 / 视频）

开拦截状态下按 `docs/remaining-tasks.md` P2-2 的 20 站清单逐站验证：

- 登录（≥2 站）、支付/结算（≥2 站）、视频播放（≥2 站）全部可用；
- 其他常用站首屏、滚动、核心交互无异常；
- 一旦误杀：先把站点加入放行站点（立即恢复），再记录被拦 URL/规则并修规则，**不要**直接扩大放行名单了事；
- 每个失败项记录：站点、URL、现象、被拦请求、放行后是否恢复。

## 4. 判定标准

- `cargo test ... adblock` 6 项全部通过；
- `python3 scripts/verify-adblock.py` 退出码 0（39 项全 PASS）；
- 启动日志出现 `lists=3`、`engine ready`、`compiled`/`reused` 且无 `compile failed`；
- 手动项：开关、放行站点、脚本守卫、cosmetic、procedural、scriptlet、Cookie 横幅、原生拦截（对应平台）符合预期；
- 误杀回归清单无阻断登录/支付/视频的问题。

## 5. 常见问题排查

| 现象 | 可能原因 | 处理 |
|---|---|---|
| 页面无 `window.__qzAdblock` | 开关关闭 / 当前站点在放行名单 | 确认设置；设置变更对已开标签即时生效 |
| 日志 `lists=0` 或只有种子拦截 | 缓存目录不存在、文件过小或校验失败（新下载未完成 / 网络失败） | 看 `adblock rule download ... failed/rejected`；联网重启后再看 |
| 有守卫但无 `compiled` 日志 | 未从终端启动看不到 stderr；或还没创建任何标签 | 终端启动并开一个标签；搜 `compile failed` |
| `content blocker conversion failed` | 列表含 adblock-rust 转 WebKit 不支持的规则形态 | 看错误信息定位规则；可临时清空 `cb/` 重生成 |
| `compile failed: ...` | WebKit 拒绝生成的 JSON（语法/字段/正则不支持） | 按错误信息修 `generate_content_blocking_chunks`，重跑单测与端到端 |
| 日志已编译但原生拦截无效 | 补挂前该页已加载的资源不回溯；请求是顶层导航或同站 | 刷新或重新导航；用跨站子资源验证 |
| 本地测试页通用 CSS 广告位未隐藏 | EasyList 含 `@@://127.0.0.1$generichide`，本地地址被豁免通用 cosmetic，只注入站点级/种子规则 | 正常现象；用真实站点或站点级规则验证 |
| procedural 规则不生效 | 规则含未支持的算子，或参数带引号 | 见 §6 支持范围；日志无 `procedural` 计数增长时查 `GUARD_JS` |
| 规则更新不生效 | 列表刷新为下次启动生效；编译缓存按 hash 失效 | 重启松针 |
| Windows 拦截请求无 403 | 放行/关闭开关；WebView2 运行时过旧；请求为同站或顶层 | 确认设置（已开标签即时生效）；仍无则查 `should_block` 逻辑 |
| 登录 / 支付页面异常 | 规则误杀第三方登录、风控或支付脚本 | 先加放行站点恢复，记录被拦请求后修规则 |

## 6. 已知限制

- **无站点专用模块**：不含 YouTube 专用播放器适配、信息流重排等针对性模块，效果取决于规则列表（EasyList / EasyPrivacy / AdGuard Chinese）的覆盖面。
- **`redirect=` 资源替换未实现**：引擎能解析但未加载本地资源做替换，这类规则按普通放行处理（不误杀，但也不替换）。
- **scriptlet 仅 uBO 1.46.0 旧模板格式（37 个）**：新版 uBO 的 ESM 模块格式无法被 `resource_assembler` 解析；`set-constant` 已针对注入上下文修补 `document.currentScript` 判断。
- **procedural 运行时支持范围**：`css-selector`、`has-text`（文本/正则）、`matches-attr`、`matches-css`（含 `-before/-after`）、`matches-path`、`min-text-length`、`upward`、`xpath`，动作支持默认隐藏、`remove`、`style`、`remove-attr`、`remove-class`；字符串参数在引擎输出中带引号，前端已 `stripQuotes`。未覆盖的算子会跳过（不误隐藏）。
- **原生规则不含 cosmetic**：adblock-rust 把 `#@#` unhide 转成 `unless-domain` 的 `css-display-none`，若直接下发会隐藏其他站点的同名 `#banner` 等元素（已实测复现），故原生层只下发 `Block` / `IgnorePreviousRules`，cosmetic 全部走页面注入。每块分片都会复制全部例外规则，WebKit 单份上限 150k 条，按 120k-例外数 切块。
- **通用 CSS 选择器表**：仅取无域名前缀的纯 CSS `##` 选择器（跳过 procedural/scriptlet/扩展语法），每页注入约 1.4 万条，按 200 条一组分 `<style>`；含 `generichide` 豁免的站点（如本地 `127.0.0.1`）不下发通用表。
- **Cookie 横幅处理仍是启发式**：匹配 Reject/拒绝类按钮或整块隐藏，不保证覆盖所有站点。
- **设置改动对已开标签即时生效**：macOS 替换 `WKUserContentController` 用户脚本（removeAllUserScripts 后重加全部标签脚本），Windows 按 id 移除/重加 WebView2 文档脚本；同时对当前文档注入新守卫（开启方向）或调用 `disable()` 撤销页面内隐藏并恢复被移除节点/属性（关闭、放行方向），无需刷新。已执行的 scriptlet 副作用与已发出的请求不会回滚/重发；站点级规则仍绑定守卫生成时的页面 host，同标签跨站导航不套用旧站规则。无痕工作区启用拦截；有尺寸的 OAuth/支付弹窗不注入脚本守卫，Windows 不走原生拦截，macOS 随父 webview 继承规则列表。
- **平台覆盖**：macOS 全链路已实测（含开关/放行实时切换与后续导航）；Windows 于 2026-12-28 完成实机回归（WebView2 分类型引擎查询、页面 URL 跟踪、守卫脚本按 id 重注册与 20 站误杀清单）。
