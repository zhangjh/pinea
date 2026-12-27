# 密码保险库验证指南（P1-6）

> 适用平台：macOS、Windows；自动化端到端脚本仅支持 macOS。
> 最后验证：2026-12-27，macOS 实机全链路通过（`scripts/verify-vault.py` 26 项断言全 PASS）；保存提示已改为页面右上角非阻断浮动卡片；用户 macOS 实机确认页内右上角保存提示与系统免密解锁（开启 + Touch ID / 系统密码解锁）无误。
> 相关文档：加密方案见 `docs/vault-crypto.md`；设计见 `docs/design.md` §7.4。
> 状态：macOS 主要链路（主密码/恢复码/页内保存卡片/系统免密解锁）已实机确认；**Windows 实机回归是合并前置门槛**（DPAPI + Windows Hello 尚未实机跑过，仅单测与交叉类型检查）；macOS 空闲/锁屏/休眠自动锁定时序、真实网站下拉等仍待补；未做外部安全审计。

## 1. 架构分层

| 层 | 实现 | 验证点 | 失效表现 |
|---|---|---|---|
| 加密与存储 | `src/rust/vault/crypto.rs`、`src/rust/vault.rs`（`vault.db`） | 三锁包裹 DEK、条目级 XChaCha20-Poly1305、恢复码、TOTP、Argon2id | 解锁报错、条目解密失败、库文件含明文 |
| 平台密钥 | `src/rust/vault/platform.rs` | macOS 登录钥匙串条目 + LocalAuthentication 用户在场（Touch ID / 系统密码）；Windows DPAPI + Windows Hello；空闲/锁屏检测 | 免密解锁按钮报错/不可用，降级主密码 |
| 自动填充 | `src/rust/vault/autofill.rs` + `autofill.js`（`VAULT_JS`、bridge、保存提示） | 下拉、填充、右上角保存/更新提示、手动填充、凭据交接 | 不弹下拉/不弹提示/填错框 |
| 外壳 UI | `src/ui/app.js`、`app.css`（`S.vault`、`renderVault`、设置卡片） | 设置卡片、首次设置/恢复码、解锁、列表/表单/生成器/安全/导入导出、锁定保存的外壳解锁面板与解锁后自动保存 | 卡片不显示、按钮无响应、事件不同步 |
| 页面注入 | `src/rust/shell/webview.rs`（非无痕标签 document-start 注入 `VAULT_JS`，仅主框架） | `typeof window.__qzVault === 'object'`；无痕页面不存在 | 注入缺失或出现在无痕页 |

数据位置：`<应用数据目录>/vault.db`（macOS `~/Library/Application Support/cn.zhangjh.pinea/`，Windows `%APPDATA%\cn.zhangjh.pinea\`），Unix 权限 `0600`；系统钥匙串条目 macOS service `cn.zhangjh.pinea.vault` / account `local-wrap-key-v1`（调试构建用 `cn.zhangjh.pinea.vault.debug`，避免 ad-hoc 签名与发布版自签名证书的 ACL 身份冲突）。

## 2. 自动填充识别启发式（`VAULT_JS`）

| 环节 | 规则 |
|---|---|
| 注入范围 | 仅顶层框架（`window.top === window`）、http/https、非无痕；document-start 执行 |
| 可见输入框 | `INPUT`，未 `disabled`/`readOnly`，尺寸 > 0，`visibility/display` 非隐藏 |
| 「新密码框」判定 | `autocomplete` 含 `new-password`；查询与自动填充一律跳过新密码框 |
| 用户名框 | 同表单内、密码框之前的可见 text/email/tel/无 type 输入（排除 `autocomplete=one-time-code`）；找不到再退而取表单内其它可见文本输入 |
| 触发查询 | `focusin`（仅 `isTrusted` 用户操作）：密码框（非新密码）获焦；或文本/邮箱框所在表单（或文档）内存在可见的非新密码框。同一页面 1.2 秒节流 |
| 下拉 | closed Shadow DOM 固定定位锚在输入框旁，列 `用户名 · 域名`（无用户名显示「（无用户名）」）；锁定时只显示一条「解锁保险库并填充密码」；点选后原生 setter 写值并派发 `input`/`change`，条目带 TOTP 时同时填 OTP 框 |
| OTP 框 | 可见的非 password/email 输入，`autocomplete=one-time-code` 或 `name/id/placeholder` 命中 `otp|one-time|验证码|两步|2fa|totp|auth code` |
| 凭据捕获 | 输入防抖（密码框 450ms；文本输入且表单内有密码框 250ms）；密码框 `change` 立即上报；`submit` 同步上报并暂存会话交接；点击按钮 / 回车后 120ms 补报。只取第一个非空密码框（优先非新密码；整页只有一个密码框时新密码框也纳入） |
| 登录成功（SPA） | 提交/点击/回车后启动监视（最长 12 秒）：密码框消失且 >450ms，或 URL 变化且 >500ms → 上报 `login-ok` |
| 登录成功（跳转） | 新文档加载完成（Rust 侧 `on_tab_loaded` 发现 120 秒内的候选 → `reportAfterLoad`）上报 `loaded{hp}`；页面无可见密码框才在右上角弹非阻断保存提示。提交同任务导航会顶掉 bridge 导航，因此提交时把凭据暂存同源同标签的 `sessionStorage.__pinea_vcred`（30 秒有效），同源新文档 document-start 读取并立即删除，加载后经 `landed` 上报，同样以 `hp=false` 判定登录完成 |

### 2.1 已知不识别场景与降级

| 场景 | 行为 | 兜底 |
|---|---|---|
| 跨域 iframe 登录（SSO / 银行嵌套登录） | 脚本只在主框架注入，iframe 内不识别 | 已知限制：手动复制（条目内可打开显示/复制） |
| closed Shadow DOM / 自绘 `contenteditable` 密码框 | 不在 `input[type=password]` 集合内 | 已知限制：手动复制 |
| 多步登录（先账号页后密码页） | 第一步无密码框不弹（不猜测账号页）；第二步同域密码页可识别 | 条目域名需覆盖实际登录主机的域名（跨站账号页如 `accounts.example.com` 要按该域名保存条目） |
| 动态插入的表单（SPA） | 脚本在 document-start 挂钩 `focusin`，后插入字段用户点击获焦时仍可查询；程序化 `focus()` 不触发（`isTrusted=false`） | 重新点击输入框，或外壳「填充当前页面」 |
| 点击后主页面被 iframe 替换的登录入口 | 主页面无密码框，不识别 | 外壳「填充当前页面」（仅当主页面本身是登录表单） |
| 非 http(s) 页面（`about:`、`file:`、`data:`） | 不注入 | 手动复制 |
| 提交前密码被页面 JS 改写（如前端哈希） | 捕获的是提交时 DOM 里的值（可能不是用户原始口令） | 已知限制：保存前可在提示里核对，或手动新增条目 |

## 3. 误填回归清单

| # | 场景 | 期望 | 自动化覆盖 |
|---|---|---|---|
| 1 | 域名精确/后缀匹配与大小写、`www.`、端口归一 | `example.com` 命中 `login.example.com`、`www.example.com`；`evil-example.com`、`example.com.evil.net` 不命中；`login.example.com` 条目不匹配 `example.com` 页面 | Rust 单测 `vault::tests::domain_normalization_and_matching`、`entries_for_host_matches_subdomains` |
| 2 | 同域多条条目 | 下拉列出全部候选，按用户名区分，选哪条填哪条 | 手动（真实下拉交互） |
| 3 | 保险库锁定时的下拉 | 只显示「解锁保险库并填充密码」；免密不可用/失败 → 关下拉弹外壳解锁 → 解锁后自动填当前页 | Playwright `页面下拉请求解锁后：解锁成功自动填充当前页面`；实机待手动点下拉 |
| 4 | 注册页（新密码 + 确认新密码，或 `autocomplete=new-password`） | 新密码框不弹下拉、不自动填旧密码；提交后（单密码框页）可提示保存新账号 | 手动 |
| 5 | 改密页（当前密码 + 新密码） | 下拉只挂在当前密码框；填充只写当前密码框，不写新密码框；保存候选取当前密码 | 手动 |
| 6 | 同密码再次登录 | 不再弹保存提示（候选被丢弃） | `vault::tests` 相关逻辑；实机待手动 |
| 7 | 改密后登录（已有同 `domain+username` 条目） | 右上角弹「更新已保存的密码？」；确认后覆盖原条目，不新增重复项 | Playwright `锁定态提示解锁并保存，更新成功后显示已更新密码`；`verify-vault.py` 断言「已有条目被更新而非新增」「未锁定时再次登录展示更新提示」 |
| 8 | 提交后立即整页跳转（同源） | 新文档右上角弹非阻断保存提示（`sessionStorage` 交接 + `landed`），页面可继续操作 | `scripts/verify-vault.py` 断言「提交后页面右上角弹出非阻断保存提示」「提示展示期间页面仍可交互」「提示固定在页面右上角」「确认保存后新凭据落库」 |
| 9 | 跨域跳转落地 | 交接键不在目标源，不误用旧候选；不把登录源的密码提示到别的站 | 已知边界（手动抽查） |
| 10 | SPA 登录（无刷新） | 密码框消失或 URL 变化后弹保存提示 | 手动 |
| 11 | 提交失败停留在登录页（仍有密码框） | 不弹保存提示（`hp=true` 时 `loaded`/`landed` 不触发） | 手动 |
| 12 | 无痕工作区 | 无 `window.__qzVault`；不弹下拉/保存提示；设置卡片显示「无痕工作区不提供自动填充」；解锁、条目读写、导入导出等命令返回「无痕工作区不提供密码保险库」 | Playwright `无痕工作区禁用`；手动确认 `typeof window.__qzVault === 'undefined'` |
| 13 | 搜索框、邮箱订阅、支付/卡号页（无密码框） | 不弹下拉、不捕获、不弹保存提示 | 手动 |
| 14 | 验证码框 / `autocomplete=one-time-code` | 不被当作 Username；条目含 TOTP 时填入验证码框 | 手动 |
| 15 | 手动「填充当前页面」 | 关闭面板并填入同主机第一条；无匹配条目/无表单 toast 提示；无痕/未解锁拒绝 | Playwright `手动填充当前页面…`、`自动填充未匹配到表单时给出提示`；`verify-vault.py` 断言「手动填充命中同域名条目」「表单已填入保存的账号密码」 |
| 16 | 锁定时保存 | 右上角提示只显示「解锁并保存」；点后在系统免密可用时直接解锁保存，否则打开外壳解锁面板（主密码只在壳内输入），解锁完成自动保存并收起页面提示；也可点「不保存」/关闭 | Playwright `调用解锁请求（带 saveToken）：解锁后自动完成保存`、`锁定态提示解锁并保存…`、`保存失败回落锁定态…`；`verify-vault.py` 断言「锁定态提示「解锁并保存」」「点「解锁并保存」打开外壳解锁界面」「解锁后自动保存并关闭面板」 |
| 17 | 跨域 iframe | 不识别、不填充（主框架脚本不碰 iframe） | 手动（已知限制） |
| 17a | 保存提示遮挡/误操作 | 浮动卡片固定在页面右上角（`top:12px; right:12px`），不铺遮罩、不抢焦点，页面其余区域可继续点击；保存成功展示「已保存密码」约 1.7 秒后自动收起；「不保存」立即收起且不写入 | Playwright `密码保险库 · 页面内右上角保存提示`（3 项）；`verify-vault.py` 断言「提示固定在页面右上角（top 12 / right 12）」「成功提示自动收起」「点「不保存」收起提示且不写入新密码」 |
| 18 | 空闲超时 / 锁屏 / 休眠 | 触发锁定：解锁面板接管当前页，页面后续提交不再缓存凭据直到重新解锁 | 手动真机（macOS 锁屏/空闲、休眠恢复） |

## 4. 自动化验证

### 4.1 Rust 单测

```bash
cargo test --manifest-path src/Cargo.toml --lib vault --offline
```

期望 20 项通过（约 22 秒，Argon2id 测试占大头）：`vault::tests::*`（设置与条目往返、三锁与恢复码、改主密码/重生成恢复码、失败退避、自动锁参数、域名匹配与后缀边界、锁定拒绝访问、导入去重）、`vault::crypto::tests::*`（AEAD 往返与 AAD 绑定、Argon2 确定性与加盐、恢复码格式、强密码生成、RFC 6238 TOTP 向量、otpauth 解析）、`vault::import::tests::*`（Chrome/Bitwarden/1Password 解析、CSV 引号换行、加密封出往返与错口令拒绝）、`vault::autofill::tests::req_id_validation`。全量 `cargo test --lib` 共 96 项。

### 4.2 前端与外壳 UI（Playwright mock）

```bash
npx playwright test tests/ui/vault.spec.js
```

期望 23 项通过，覆盖：设置卡片状态与自动锁下拉、无痕禁用、首次设置校验与恢复码强制确认（Esc 阻止关闭）、主密码/恢复码/系统解锁（macOS Touch ID 与 Windows Hello 文案）、锁定与设置卡片同步、条目增删改查与搜索、TOTP chip 与倒计时、生成器长度/字符集/回填表单、改主密码、重新生成恢复码二次确认、系统免密开关与无平台降级说明、加密导出校验与路径展示、CSV 导入与加密备份口令、带 `saveToken` 的外壳解锁请求后自动保存、保存后页面下拉解锁自动填充、手动填充与未匹配提示、`vault-changed`/`vault-locked` 事件切换视图，以及直接加载 `src/rust/vault/autofill.js` 的页面内右上角保存提示 3 项（未锁定保存并自动收起、锁定/更新态解锁保存、失败回落与关闭）。

### 4.3 macOS 实机端到端

先构建 debug 版本（调试构建 Argon2 未优化，脚本已把等待时间放宽）：

```bash
cargo build --manifest-path src/Cargo.toml
python3 scripts/verify-vault.py
```

脚本行为：在 `/tmp` 建隔离 HOME 启动 `src/target/debug/pinea`（不读写真实数据目录），本地起 HTTP 服务在 `127.0.0.1:8766` 提供 `/login.html` 与 `/welcome.html`，通过 `PINEA_E2E` 驱动真实外壳 UI 与页面；脚本会关闭系统免密解锁（`vault_os_disable`）走纯主密码/恢复码链路；调试构建下设置 `PINEA_E2E` 时系统钥匙串读写直接跳过（隔离 HOME 下登录钥匙串不可用，`SecItemAdd` 会挂起等待系统解锁对话框），并设置 `PINEA_E2E_NO_AUTOLOCK=1`（隔离会话可能处于锁屏状态，跳过自动锁定以免设置/解锁后立即被锁回；仅调试构建生效）。调试构建下主线程生成广告内容拦截规则可能超过 10 秒，`PINEA_E2E` 下主线程同步调度超时放宽到 45 秒（仅调试构建生效）。

26 项断言：初始状态（可用/未创建/锁定）、设置页卡片「尚未创建」、首次设置界面、过短主密码拦截、「恢复码 8 组 4 位」、确认恢复码进入列表、新增条目入列表、锁定切解锁界面、错误主密码提示「主密码不正确」、主密码解锁载入条目、小写恢复码解锁、登录页注入 `__qzVault`、手动填充命中、「表单填入 alice/pinea-secret-9」；提交后右上角非阻断提示（标题/站点/用户名，页面无遮罩且仍可交互、位置 `top 12 right 12`）、点保存进入「已保存密码」并约 1.7 秒自动收起、新凭据落库两条；锁定后改密登录显示「解锁并保存」与锁提示、点解锁打开外壳解锁面板、输入主密码后自动保存并关闭面板（页面提示同步收起、条目原地更新为 `bob=newpass-88` 不新增）；再次登录显示「更新已保存的密码？」、点「不保存」收起提示且不写入 `newpass-99`；`vault.db` 权限 `0600`、`vault.db` 不含主密码/明文密码/备注。

### 4.4 真机待验清单

图例：✅ 已实机通过 · ⏳ 待验（其中 Windows 实机为 **PR 合并前置门槛**）。

- ✅ **macOS 系统免密解锁（用户实机确认）**：绑定系统免密解锁 → 锁定 → 点「使用 Touch ID / 系统密码 解锁」经 LocalAuthentication 弹 Touch ID（可回退系统密码）并读登录钥匙串条目还原 DEK，通过。（自动化脚本不覆盖真人验证；隔离 HOME 下登录钥匙串不可用，调试构建在 `PINEA_E2E` 下跳过钥匙串读写。）
- ⏳ macOS 取消/验证失败分支、空闲超时（把超时调到 5 分钟或临时缩短）、锁屏（Ctrl+Cmd+Q）、合盖休眠恢复后的自动锁定时序。（手动锁定与重新解锁已随全链路验证；取消 Touch ID 后的提示与降级主密码尚未单独确认。）
- ⏳ 真实网站的下拉与右上角保存提示交互：右上角卡片观感已由用户实机确认 ✅；登录页下拉外观、键盘/点击选择、锁定态「解锁保险库并填充密码」、OTP 联动，以及卡片在不同配色/滚动/窄视口下的观感仍待补。
- ⏳ 误填回归清单中标注「手动」的条目（注册/改密/SPA/多步登录/跨域 iframe/无痕/非 http(s)）。
- ⏳ **Windows 实机（合并前置门槛）**：DPAPI 读写、Windows Hello 弹窗（`UserConsentVerifierInterop` + 主窗口 HWND）、`GetLastInputInfo` 空闲计时、WebView2 下 `VAULT_JS` 注入与页内右上角保存卡片（`with_initialization_script`）。本机仅通过独立最小 crate 对 `platform.rs` 的 Windows 分支做类型检查。
