# 松针密码保险库加密方案（公开设计文档）

> 适用版本：v1（2026-12-27 随 P1-6 落地）
> 代码位置：`src/rust/vault.rs`、`src/rust/vault/crypto.rs`、`src/rust/vault/platform.rs`、`src/rust/vault/import.rs`
> 设计依据：`docs/design.md` §7.4。本文是 `design.md` 承诺的「加密方案公开设计文档」，描述**实际实现**。
> 状态：macOS 主流程（首次设置、主密码/恢复码解锁、保存提示、自动填充、落库与导出）已实机验证；
> Windows 分支已于 2026-12-28 实机补验（DPAPI + Windows Hello 解锁与保存提示链路，见 `docs/vault-verify.md`）。

## 1. 范围

| 项目 | 方案 |
|---|---|
| 条目存在哪 | 应用数据目录下的独立 SQLite 数据库 `vault.db`（WAL），Unix 权限 `0600`；不存系统钥匙串，不混入 `pinea.db` |
| 条目怎么加密 | 随机 256 位 DEK + XChaCha20-Poly1305 **条目级**加密（每条独立 24 字节随机 nonce，AAD 绑定条目 id 与域名） |
| DEK 怎么保护 | 三把锁分别把同一个 DEK 包裹成三份密文：主密码（Argon2id）、恢复码（Argon2id）、系统钥匙串（Keychain / DPAPI + Hello） |
| 密钥材料落盘 | 只有被包裹后的 DEK、KDF 参数、盐与平台 token；**DEK 明文永不落盘**，解锁后只存在于进程内存（`zeroize::Zeroizing` 包裹，锁定时释放并清零） |
| 换机 / 重装 | 加密导出导入（用户自带口令，独立 Argon2id 派生）；E2E 同步（2026-12-27 已落地，WebDAV，免费）只同步密文条目 + 主密码包裹的 DEK，云端零知识 |
| 不加密的元数据 | `entries` 表的 `id / domain / url / title / username / has_totp / 时间戳` 为明文，用于按域名查询与列表排序；密码、TOTP 密钥、备注在密文 `blob` 内 |
| 平台下限 | macOS 11+（Keychain Access Control、CoreGraphics 空闲/锁屏 API）；Windows 10 1809+（DPAPI、`UserConsentVerifier`）；其他平台仅支持主密码 / 恢复码（系统免密解锁不可用，界面文案自动降级） |

## 2. 威胁模型

**设计目标（能防）**

- `vault.db` 或整盘备份被拷走：没有主密码 / 恢复码 / 本机系统账号，无法解出条目；密码学保护不依赖文件权限。
- 离线暴力破解主密码：Argon2id 内存硬 + 每条目独立密钥 + 高熵恢复码；系统免密那条路的 `os_wrap` 依赖本机系统凭据（macOS 登录钥匙串条目 + LocalAuthentication 用户在场验证；Windows DPAPI CurrentUser + Windows Hello），只拷走数据库无法解出 LK。
- 页面脚本伪造来源：保存提示的展示与填充候选均由 Rust 侧按标签实际 `current_url` 判定域名，不信任页面自报的 origin；页面只能拿到「同域名候选列表」，以及自己这个标签待确认保存的 token 与站点/用户名（无密码）。
- 无痕工作区泄漏：无痕标签不注入页面脚本、不读写保险库、不弹保存提示。
- 离开电脑未锁屏：闲置超时（默认 15 分钟，可调 5/15/30/60/不自动锁）+ 系统锁屏 / 休眠触发锁定。

**明确不防（共同边界，与非本功能）**

- 已解锁期间同用户权限的恶意软件 / 注入的恶意代码读取进程内存或操作外壳 UI。这是所有桌面密码管理器的共同边界，靠自动锁定与系统安全兜底。
- 页面自身的脚本读取用户已输入到 DOM 里的密码（浏览器无法阻止页面读取自己的表单）。
- 明文元数据（域名、用户名、标题）泄露访问过哪些站点——这是按域名自动填充必须付出的代价；密码、TOTP 密钥、备注始终加密。
- 物理侧信道、冷启动内存取证、被攻陷的系统钥匙串 / 系统账号（钥匙串只提供本机系统账号级别的保护）。

## 3. 密钥层级

```
                 ┌──────────────────────────────────────────────┐
                 │  随机 DEK（32 字节，OsRng），仅解锁期间在内存 │
                 └──────────────────────────────────────────────┘
                     ▲               ▲                    ▲
     包裹（seal）    │               │                    │      包裹（seal）
      AAD=master:v1 │               │ AAD=recovery:v1    │      AAD=os:v1
                 ┌──┴──────┐   ┌────┴──────────┐   ┌─────┴────────┐
                 │ KEK_m   │   │ KEK_r         │   │ LK（随机 32B）│
                 │ Argon2id│   │ Argon2id      │   │ 存入系统钥匙串 │
                 │(主密码) │   │(恢复码+独立盐) │   │ 或 DPAPI 加密 │
                 └─────────┘   └───────────────┘   └──────────────┘
```

- 三份包裹密文都用同一套 `seal()`（XChaCha20-Poly1305，`nonce || ciphertext`），AAD 固定字符串区分用途，防止一份包裹被挪到另一把锁下。
- 主密码与恢复码各有**独立随机盐**（16 字节）和各自 AEAD 的 nonce；恢复码盐的 KDF 参数复用主密码那份（随库落盘）。
- 锁定只丢内存里的 DEK 并清空候选与待确认保存；解锁任一把锁都是还原同一个 DEK，因此三把锁互不依赖（主密码忘了还能用恢复码重设）。
- 修改主密码只重新包裹 DEK（换新盐、新 nonce、新包裹），**不重加密任何条目**，也不改恢复码；重新生成恢复码只替换恢复码包裹，旧恢复码立即失效。

## 4. 算法与参数

| 用途 | 算法 | 参数 / 说明 |
|---|---|---|
| 口令派生 | Argon2id（`argon2` 0.5） | `m = 65536 KiB (64 MiB)`，`t = 3`，`p = 1`，16 字节随机盐；参数随库存入 `meta.master_params`，调参不影响旧库 |
| 恢复码派生 | Argon2id | 同上参数；输入为规范化后的恢复码（去空白、去 `-`/`_`、转大写） |
| 包裹 / 条目 / 导出加密 | XChaCha20-Poly1305（`chacha20poly1305` 0.10） | 256 位密钥，24 字节随机 nonce（`OsRng`），密文格式 `nonce(24) \|\| ciphertext+tag`；每次加密新 nonce |
| 随机数 | `rand::rngs::OsRng` | DEK、盐、nonce、恢复码、本地解锁密钥、生密码全部取自系统 CSPRNG |
| 内存清零 | `zeroize::Zeroizing` | DEK、KEK、LK、恢复码派生密钥、捕获到的页面密码在离开作用域时清零 |
| TOTP | HMAC-SHA1 / SHA256 / SHA512（`hmac` + `sha1`/`sha2`） | 30 秒周期，6 位（解析 `otpauth://` 的 `period/digits/algorithm`），RFC 6238 测试向量验证 |
| 强密码生成 | `OsRng` + 去除易混淆字符 | 默认 20 位，大小写+数字+符号可分别开关（`ABCDEFGHJKLMNPQRSTUVWXYZ`、`abcdefghijkmnopqrstuvwxyz`、`23456789`） |
| Base64 | 标准字母表带填充 | 用于 `meta` 与导出文件里的字节串编码 |

AAD 常量（`src/rust/vault.rs`、`import.rs`）：

| 用途 | AAD |
|---|---|
| 主密码包裹 DEK | `pinea-vault:master:v1` |
| 恢复码包裹 DEK | `pinea-vault:recovery:v1` |
| 系统解锁包裹 DEK | `pinea-vault:os:v1` |
| 条目密文 | `pinea-vault:entry:v1:{id}:{domain}` |
| 加密导出文件 | `pinea-vault:export:v1` |

AAD 里的版本前缀（`:v1`）为后续升级算法或格式留出空间。

## 5. 存储格式

### 5.1 `vault.db`（SQLite，WAL 模式，Unix 0600）

`meta(key TEXT PRIMARY KEY, value TEXT NOT NULL)`：

| key | 值 |
|---|---|
| `master_salt` / `master_params` / `master_wrap` | 主密码盐（base64）、`m=65536,t=3,p=1`、主密码包裹密文（base64） |
| `recovery_salt` / `recovery_wrap` | 恢复码盐、恢复码包裹密文 |
| `os_backend` / `os_token` / `os_wrap` | 系统后端名（`keychain` / `dpapi`）、平台 token、LK 包裹的 DEK 密文；三项齐全才算启用系统免密解锁 |
| `auto_lock_minutes` | 自动锁定分钟数（0/5/15/30/60，默认 15） |
| `created_at` | 创建时间（毫秒） |

`entries(id TEXT PRIMARY KEY, domain TEXT, url TEXT, title TEXT, username TEXT, has_totp INTEGER, created_at INTEGER, updated_at INTEGER, last_used_at INTEGER, blob BLOB)` + `idx_entries_domain`：

- 明文列：`id`（随机 `ve_` 前缀）、规范化域名 `domain`（小写、去 scheme/路径/端口、去 `www.`）、`url`、`title`、`username`、`has_totp`、时间戳。
- `blob` = `seal(DEK, AAD="pinea-vault:entry:v1:{id}:{domain}", JSON)`；JSON 字段：`password`、`totp`（`otpauth://` URI 或裸 base32 密钥）、`notes`，以及可选的 `url`/`title` 覆盖值。
- 同一 `domain + username` 重复保存时走 upsert（更新已存在条目）。导入也按 `domain + username` 去重。

### 5.2 加密导出文件（`.json`，保存到下载目录）

```json
{
  "format": "pinea-vault-export",
  "version": 1,
  "kdf": { "salt": "<base64 16B>", "m": 65536, "t": 3, "p": 1 },
  "blob": "<base64(nonce||ciphertext)，明文为 {\"entries\":[...]} JSON>"
}
```

导出密钥 = Argon2id(用户输入的导出密码，独立随机盐，默认参数)，AEAD AAD = `pinea-vault:export:v1`。导出密码至少 8 个字符；导出内容为**明文条目**（密码/TOTP/备注），由导出密码重新加密，与主密码无关（可以设不同的口令交给别人恢复）。

## 6. 三把锁的实现

| 锁 | macOS 实现 | Windows 实现 | 不可用 / 失败时 |
|---|---|---|---|
| 主密码 | 始终可用；首次设置要求 ≥8 字符；连续错 5 次起每次追加 30 秒冷却，封顶 5 分钟 | 同左 | —— 跨平台恢复根 |
| 恢复码 | 首次设置生成一次性展示（需点「我已妥善保存」才能关闭，Esc/遮罩不可关）；`XXXX-XXXX-…` 共 8 组 32 字符（20 字节随机 → base32 无填充 → 每 4 位分组） | 同左 | —— |
| 系统免密解锁 | 本地解锁密钥 LK（随机 32B）写入登录钥匙串普通通用密码条目（service `cn.zhangjh.pinea.vault`，调试构建加 `.debug` 后缀；account `local-wrap-key-v1`；ACL 默认只信任创建它的应用签名）；读取前先调用 LocalAuthentication `evaluatePolicy(LAPolicyDeviceOwnerAuthentication)` 要求 Touch ID（失败可回退系统登录密码）在场，通过后才读条目；`meta.os_wrap = seal(LK, AAD_OS, DEK)` | LK 经 DPAPI `CryptProtectData`（CurrentUser）加密后 base64 存 `meta.os_token`（无额外钥匙串条目）；解锁前调用 `UserConsentVerifierInterop::RequestVerificationForWindowAsync` 触发 Windows Hello，验证失败/取消报错，未配置 Windows Hello 时直接走 DPAPI 解密 | 设置时尝试绑定失败仅提示、不影响主密码；解锁时 `load_local_key` 失败返回错误由界面提示改用主密码；其他平台 `os_backend = ""`，设置页隐藏该行并显示「本平台仅支持主密码解锁」 |

- 绑定系统解锁时先删除旧钥匙串条目再写入（重建条目与 ACL，确保只信任当前签名），旧 `os_wrap` 被覆盖，旧 LK 立即作废。
- 关闭系统免密解锁会删除钥匙串条目 / 清空 `os_token`、`os_wrap`、`os_backend`（只解绑，不影响条目与主密码）。
- `vault_unlock_os` 命令流程：锁外读取 LK 材料 → 平台验证并取出 LK → 锁内 `open(LK, AAD_OS, wrap)` 还原 DEK。
- 平台说明（macOS 为什么不用 `kSecAttrAccessControl`）：带访问控制的条目只存在于数据保护钥匙串，而它要求应用带 Apple 签发的 `application-identifier` 权限；松针用本机自签名证书分发（无团队 ID / 描述文件），写入必报 `errSecMissingEntitlement(-34018)`。因此 macOS 实现是「登录钥匙串普通条目（ACL 默认只信任本应用签名）+ 应用读取前用 LocalAuthentication 强制用户在场」：Touch ID / 系统密码由系统弹窗完成，但该强制发生在应用侧；若有其它本机进程读取该条目，系统弹出的是登录钥匙串密码框（同样需要本机系统账号密码），属于同级的本机账号守卫。Windows 的 Hello 弹窗需要主窗口 HWND（`shell/window.rs` 启动时调用 `vault::platform::set_main_hwnd`）。

## 7. 解锁会话与自动锁定

- 启动即锁定（内存解锁态为空），每次启动都需要解锁；`os_unlock` 已绑定且系统验证通过时可由「使用 Touch ID / 系统密码解锁」「使用 Windows Hello 解锁」一键解锁。
- 后台 GC 每 4 秒 tick 调 `vault::tick`：
  - 系统空闲秒数：macOS `CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType)`；Windows `GetLastInputInfo` 与 `GetTickCount` 差值；空闲 ≥ 设定分钟数 → 锁定。
  - 屏幕锁定：macOS 读 `CGSessionCopyCurrentDictionary` 的 `CGSSessionScreenIsLocked` → 锁定；Windows 无等价可靠查询，由空闲计时兜底（锁屏时无输入，空闲继续累积）。
  - 休眠 / 睡眠：相邻两次 tick 间隔超过 90 秒视作挂起恢复，直接锁定。
- 超时选择：不自动锁 / 5 / 15 / 30 / 60 分钟，落盘 `meta.auto_lock_minutes`；非法值回退 15。
- 锁定即清空：内存 DEK、页面凭据候选（`candidates`，120 秒 TTL）、待用户确认的保存（`pending_saves`，10 分钟 TTL）。
- 解锁失败退避：`failed_attempts` 连续 5 次起每次 +30 秒阻断（封顶 300 秒），阻断期间界面显示倒计时并禁用提交；任一锁成功即清零计数。

## 8. 自动填充与保存提示的安全模型

- **注入范围**：`VAULT_JS` 只在主框架、http/https 页面、非无痕工作区、document-start 注入（`if (window.top !== window) return`；无痕标签不注入）。页面没有外壳 IPC，只能把信号编码成 `pinea-bridge://vault?d=…`，用 `window.open(url, '_blank')` 发出（外壳在 new-window 回调识别并 `Deny`，交 Rust 处理；`window.open` 在 document-start 捕获原生引用，避免被页面脚本覆盖）。不用顶层导航：WebView2 取消导航仍会触发 `beforeunload` 并抢走输入焦点（Linux WebKitGTK 拦截非手势 `window.open`，脚本按 UA 含 Linux 时退回顶层导航）。
- **来源判定**：Rust 侧 `handle_bridge` 一律用 `core.tabs[tab_id].current_url` 解析主机与 origin（`tab_site`），页面自报的域名不参与任何判断；无痕标签与非 http(s) 直接丢弃。
- **域名匹配**：`normalize_site` 去 scheme/路径/端口、小写、去 `www.`；`domain_matches(entry_domain, page_host)` 为相等或 `page_host` 以 `.{entry_domain}` 结尾（`login.example.com` 命中 `example.com` 条目，`evil-example.com` 不命中；`login.example.com` 条目不会匹配 `example.com` 页面）。
- **下拉查询**（`q`）：页面在密码框获焦时上报请求 id，Rust 只回本域名条目（解锁态）或 `locked: true` / `{closed:true}`；页面把候选渲染在 closed Shadow DOM 且不发起任何网络请求。页面从下拉选条目时外壳 `touch_entry` 记录 `last_used_at`。
- **页面内解锁**（`unlock`）：点「解锁保险库并填充密码」→ Rust 先在锁内尝试系统免密解锁（`try_os_unlock`），成功直接回传同域名条目；失败/不可用则关下拉并弹外壳解锁面板，解锁成功后自动填充当前页面。
- **凭据候选**（`cred` / `landed`）：页面输入时防抖上报用户名+密码，Rust 只在保险库已初始化且标签非无痕时保存（120 秒 TTL）；密码 ≤1024、用户名 ≤320。表单提交触发的顶层导航可能与同一任务的 bridge 消息竞态（新文档先提交、凭据按新主机归属），因此提交瞬间页面把凭据暂存**同源、同标签**的 `sessionStorage`（键 `__pinea_vcred`，30 秒内有效），同源新文档在 document-start 读取后立即 `removeItem` 并通过 `landed` 上报，无可见密码框即视为登录完成。跨域重定向读不到该键，等同于不生效；无提交动作的离页（`pagehide`）会清掉暂存。
- **保存 / 更新提示**：`maybe_prompt_save` 生成随机 token 后调用页面内 `window.__qzVault.showSave({token, mode, origin, host, username, locked, canOsUnlock})`，在页面右上角以 **open Shadow DOM 浮动卡片**展示（无全屏遮罩、不阻断页面操作、不自动抢焦点），**不含明文密码**；卡片只有站点、用户名和操作按钮，页面 DOM 里没有任何秘密。已有同 `domain+username` 且密码相同则不再提示；不同则提示「更新已保存的密码？」。
  - 用户点「保存密码 / 更新密码 / 不保存」时，页面只通过 `pinea-bridge://vault` 的 `save` 消息回传 `{token, action}`；Rust 校验 token 属于**当前标签且当前主机一致**后才处理。`save`/`dismiss` 仅作用于该页面自己刚刚上报的 pending 凭据，不泄露条目密码；页面即使伪造 token 也只能影响自己的待保存项。
  - 锁定时卡片只显示「解锁并保存」：Rust 先尝试系统免密解锁（成功则直接落库）；不可用或失败则打开外壳解锁面板（**主密码从不在页面内输入**），由外壳在解锁后调用 `vault_save_prompt_answer` 完成保存并收起页面提示。
  - 保存成功/失败通过 `window.__qzVault.saveResult(token, {ok, done, updated, msg})` 回写卡片状态；外壳解锁路径带回 `hideNow` 立即收起，改用外壳 toast 确认，避免重复提示。
  - 被页面脚本强删 DOM 隐藏提示：页面本来就能遮挡自己的 UI，最坏结果是用户这次没被提示保存；不会导致错误填充、读到已有密码或把凭据发送出去。
- **手动填充兜底**：`vault_fill_active` 由外壳「填充当前页面」触发，仅在当前标签为 http(s) 非无痕页面时按主机匹配条目并注入 DOM（先尝试系统免密解锁，锁定且不可用则报错）。无外壳 IPC、无明文回传外壳。

## 9. 导入、导出与来源

- **导入**（需已解锁）：自动识别松针加密导出、Bitwarden JSON、以及 CSV（Chrome / Bitwarden / 1Password 导出列名差异）；拒绝 Bitwarden `encrypted:true` 的 JSON 并提示先导出未加密文件；加密备份缺口令时报「这是加密备份，需要输入导出密码」。
- 导入按 `domain + username` 去重（存在则更新并计数 `updated`，否则 `imported`）；缺少网址的行跳过并计入 `skipped` / `warnings`；域名取导入行的 URL 主机规范化为 `normalize_site` 结果，CSV 中无 URL 时按列名/自定义域名回退。
- **导出**：只导出自有保险库，口令由用户在导出面板输入（≥8 字符、两次一致），写下载目录 `pinea-vault-export-<UTC 时间戳>.json`，返回路径供界面展示与复制。导出文件是密文包（见 5.2），可使用不同口令，忘记口令无法恢复。
- E2E 同步随 WebDAV 同步（密文条目 + 主密码包裹的 DEK 随同步批次上传，新设备填 WebDAV + 主密码恢复）。未开同步时以加密导出备份兜底（界面文案已提示导出）。

## 10. 已知边界与未做项

- 安全边界以本文档公开设计为准。
- 本机内存中已解锁的 DEK 对同用户权限恶意软件可见（所有桌面密码管理器的共同边界）。
- 解锁态下明文条目在渲染进程/外壳 UI 中展示（用户自己点「显示密码」时才回传明文）。
- 平台差异：Windows 的 Hello 提示依赖系统可用验证器，无验证器时降级为仅 DPAPI 保护 + 主密码；Linux 等平台没有系统免密解锁；Windows 实机 DPAPI 读写、Windows Hello 解锁与保存提示链路已于 2026-12-28 补验通过（空闲计时未单独实机确认），macOS 真机 Touch ID 取消分支与锁屏/休眠自动锁定时序仍待确认。
- 自动填充识别上限：跨域 iframe 登录、closed Shadow DOM 内的表单、纯 `contenteditable` 密码框、多步登录的跨域账号页不识别；手动填充按当前主页面主机匹配，同样不作用于 iframe。详见 `docs/vault-verify.md` 的启发式与误填回归清单。
- 未做：Passkey 存保险库（走系统 WebAuthn）、信用卡/地址填充、弱密码检查、泄露监测、移动端、家庭共享。
