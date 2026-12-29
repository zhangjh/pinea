//! 平台密钥托管与空闲检测：
//! - macOS：本地解锁密钥存入登录钥匙串通用密码条目，严格说条目本身是
//!   「普通条目」——数据保护钥匙串的 `kSecAttrAccessControl` 要求应用带 Apple
//!   签发的 `application-identifier` 权限，本机自签名证书下必报
//!   `errSecMissingEntitlement`；因此读取前单独用 LocalAuthentication 做本机
//!   身份验证（Touch ID，失败可回退登录密码），再读钥匙串条目。
//! - Windows：本地解锁密钥由 DPAPI（CurrentUser）加密，密文存 `vault.db` meta；
//!   读取前先走 Windows Hello 验证（有可用验证器时），失败回退主密码。
//! - 其他平台：不支持，保险库只走主密码 / 恢复码。

use zeroize::Zeroizing;

#[cfg(windows)]
use std::sync::atomic::{AtomicIsize, Ordering};

#[cfg(windows)]
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

/// 记录主窗口 HWND，供 Windows Hello 的系统验证对话框挂靠。
#[cfg(windows)]
pub fn set_main_hwnd(h: isize) {
    MAIN_HWND.store(h, Ordering::Relaxed);
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password_options,
        PasswordOptions,
    };

    // 调试构建（cargo 直接产出的 ad-hoc 二进制）与发布版（固定自签名证书）的
    // 钥匙串 ACL 身份不同，用不同条目名避免调试版建的条目让发布版读取时弹框。
    #[cfg(debug_assertions)]
    const SERVICE: &str = "cn.zhangjh.pinea.vault.debug";
    #[cfg(not(debug_assertions))]
    const SERVICE: &str = "cn.zhangjh.pinea.vault";
    const ACCOUNT: &str = "local-wrap-key-v1";
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

    // LocalAuthentication：系统身份验证（Touch ID，失败可回退登录密码）。
    #[link(name = "LocalAuthentication", kind = "framework")]
    extern "C" {}

    pub fn os_backend() -> &'static str {
        "keychain"
    }

    pub fn store_local_key(lk: &[u8]) -> Result<Vec<u8>, String> {
        // 为什么不用 kSecAttrAccessControl：带访问控制的条目只存在于数据保护
        // 钥匙串，而数据保护钥匙串要求应用带 Apple 签发的 application-identifier
        // 权限；松针用本机自签名证书分发（无团队 ID / 描述文件），写入必报
        // errSecMissingEntitlement(-34018)。改为普通登录钥匙串条目（ACL 默认只
        // 信任本应用），用户存在性验证由 load_local_key 里的 LocalAuthentication
        // 完成。先删旧条目再写入：旧条目可能带不同的 ACL。
        if skip_for_e2e() {
            return Err("E2E 隔离环境跳过系统钥匙串".into());
        }
        let _ = delete_generic_password(SERVICE, ACCOUNT);
        let mut opts = PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
        opts.set_label("松针密码保险库");
        opts.set_description("松针内置密码保险库的本地解锁密钥（受登录钥匙串与本机身份验证保护）");
        set_generic_password_options(lk, opts).map_err(|e| format!("写入系统钥匙串失败: {e}"))?;
        // 钥匙串条目本身不需要额外 token。
        Ok(Vec::new())
    }

    pub fn load_local_key(_token: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
        if skip_for_e2e() {
            return Err("E2E 隔离环境跳过系统钥匙串".into());
        }
        // 先做系统身份验证（Touch ID / 登录密码），通过后才读钥匙串条目。
        verify_user_presence("验证身份以解锁松针密码保险库")?;
        let raw = get_generic_password(SERVICE, ACCOUNT).map_err(|e| {
            if e.code() == ERR_SEC_ITEM_NOT_FOUND {
                "系统钥匙串中未找到解锁密钥，请改用主密码解锁后重新开启系统免密解锁".to_string()
            } else {
                format!("读取系统钥匙串失败: {e}")
            }
        })?;
        let mut key = Zeroizing::new([0u8; 32]);
        if raw.len() != 32 {
            return Err("系统钥匙串中的密钥长度异常".into());
        }
        key.copy_from_slice(&raw);
        Ok(key)
    }

    pub fn delete_local_key() {
        if skip_for_e2e() {
            return;
        }
        let _ = delete_generic_password(SERVICE, ACCOUNT);
    }

    const SYNC_ACCOUNT: &str = "sync-wrap-key-v1";

    /// 同步密钥的系统钥匙串托管：与保险库 DEK 同级保护，但读取不做
    /// 用户在场验证——同步要无感知后台运行，每会话弹 Touch ID 等于
    /// 没做。条目 ACL 默认只信任本应用，登录钥匙串随系统账号解锁。
    pub fn store_sync_key(key: &[u8]) -> Result<Vec<u8>, String> {
        if skip_for_e2e() {
            return Err("E2E 隔离环境跳过系统钥匙串".into());
        }
        let _ = delete_generic_password(SERVICE, SYNC_ACCOUNT);
        let mut opts = PasswordOptions::new_generic_password(SERVICE, SYNC_ACCOUNT);
        opts.set_label("松针同步");
        opts.set_description("松针 WebDAV 同步密钥（受登录钥匙串保护，免密自动同步）");
        set_generic_password_options(key, opts)
            .map_err(|e| format!("写入系统钥匙串失败: {e}"))?;
        Ok(Vec::new())
    }

    pub fn load_sync_key(_token: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
        if skip_for_e2e() {
            return Err("E2E 隔离环境跳过系统钥匙串".into());
        }
        let raw = get_generic_password(SERVICE, SYNC_ACCOUNT).map_err(|e| {
            if e.code() == ERR_SEC_ITEM_NOT_FOUND {
                "系统钥匙串中未找到同步密钥".to_string()
            } else {
                format!("读取系统钥匙串失败: {e}")
            }
        })?;
        let mut key = Zeroizing::new([0u8; 32]);
        if raw.len() != 32 {
            return Err("系统钥匙串中的同步密钥长度异常".into());
        }
        key.copy_from_slice(&raw);
        Ok(key)
    }

    pub fn delete_sync_key() {
        if skip_for_e2e() {
            return;
        }
        let _ = delete_generic_password(SERVICE, SYNC_ACCOUNT);
    }

    /// 调试端到端脚本在隔离 HOME 下运行：此时登录钥匙串不可用（SecItemAdd
    /// 会挂起等待系统解锁对话框），跳过系统钥匙串读写，避免测试进程卡死。
    fn skip_for_e2e() -> bool {
        cfg!(debug_assertions) && std::env::var_os("PINEA_E2E").is_some()
    }

    /// 用 LocalAuthentication 要求本机用户在场：
    /// `LAPolicyDeviceOwnerAuthentication`（2）= Touch ID，失败/不可用时回退
    /// 系统登录密码。回调在系统私有队列，这里用 channel 阻塞等待结果。
    fn verify_user_presence(reason: &str) -> Result<(), String> {
        use block2::RcBlock;
        use objc2::rc::{autoreleasepool, Retained};
        use objc2::runtime::{AnyClass, Bool};
        use objc2_foundation::NSString;
        use std::sync::mpsc;
        use std::time::Duration;

        const POLICY_DEVICE_OWNER_AUTH: i64 = 2;
        // 用户输密码 / 按 Touch ID 需要时间；超时只兜底防止线程永久挂住。
        const VERIFY_TIMEOUT: Duration = Duration::from_secs(120);

        let Some(cls) = AnyClass::get(c"LAContext") else {
            return Err("系统身份验证不可用".into());
        };
        autoreleasepool(|_| {
            // SAFETY: `+[LAContext new]` 返回 +1 实例；Retained 接管后在此作用域末尾释放。
            let ctx = unsafe {
                let raw: *mut AnyObject = msg_send![cls, new];
                Retained::from_raw(raw)
            }
            .ok_or("系统身份验证不可用")?;
            let mut err: *mut AnyObject = std::ptr::null_mut();
            // SAFETY: 两个参数与 `-canEvaluatePolicy:error:` 签名一致。
            let can: Bool = unsafe {
                msg_send![&*ctx, canEvaluatePolicy: POLICY_DEVICE_OWNER_AUTH, error: &mut err]
            };
            if !can.as_bool() {
                return Err(format!("本机无法使用系统身份验证：{}", la_err_text(err)));
            }
            let (tx, rx) = mpsc::channel::<Result<(), String>>();
            // 回调签名：^(BOOL success, NSError *error)
            let done = RcBlock::new(move |ok: Bool, e: *mut AnyObject| {
                let res = if ok.as_bool() {
                    Ok(())
                } else {
                    Err(la_err_text(e))
                };
                let _ = tx.send(res);
            });
            let reason = NSString::from_str(reason);
            // SAFETY: block 存活到函数返回；reply 只会被调用一次。
            let _: () = unsafe {
                msg_send![&*ctx,
                    evaluatePolicy: POLICY_DEVICE_OWNER_AUTH,
                    localizedReason: &*reason,
                    reply: &*done
                ]
            };
            match rx.recv_timeout(VERIFY_TIMEOUT) {
                Ok(r) => r,
                Err(_) => Err("系统身份验证超时".into()),
            }
        })
    }

    /// 把 LocalAuthentication 的 NSError 转成用户可读文案。
    fn la_err_text(err: *mut AnyObject) -> String {
        if err.is_null() {
            return "系统身份验证未通过".into();
        }
        let code: i64 = unsafe { msg_send![err, code] };
        match code {
            -128 => "已取消系统身份验证".into(),   // LAErrorUserCancel
            -1 => "系统身份验证未通过".into(),     // LAErrorAuthenticationFailed
            -4 => "系统身份验证被中断".into(),     // LAErrorSystemCancel
            -5 => "本机尚未设置登录密码".into(),   // LAErrorPasscodeNotSet
            -6 => "本机不支持系统身份验证".into(), // LAErrorBiometryNotAvailable
            -7 => "尚未录入 Touch ID，请在系统设置中添加指纹".into(), // LAErrorBiometryNotEnrolled
            -8 => "Touch ID 已停用，请先用登录密码解锁".into(), // LAErrorBiometryLockout
            -9 => "系统身份验证被应用取消".into(), // LAErrorAppCancel
            -1004 => "当前无法显示系统身份验证".into(), // LAErrorNotInteractive
            _ => {
                let desc: *mut AnyObject = unsafe { msg_send![err, localizedDescription] };
                if desc.is_null() {
                    return format!("系统身份验证失败（错误码 {code}）");
                }
                // SAFETY: `localizedDescription` 返回 NSString；在本函数内有效。
                let s: &objc2_foundation::NSString =
                    unsafe { &*(desc as *const objc2_foundation::NSString) };
                format!("系统身份验证失败：{}", s.to_string())
            }
        }
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
        fn CGSessionCopyCurrentDictionary() -> core_foundation::base::CFTypeRef;
    }

    /// 系统范围内距最后一次键鼠输入过去的秒数。
    pub fn idle_seconds() -> u64 {
        // kCGEventSourceStateCombinedSessionState = 0, kCGAnyInputEventType = 0xFFFFFFFF
        let s = unsafe { CGEventSourceSecondsSinceLastEventType(0, 0xFFFF_FFFF) };
        if s.is_finite() && s > 0.0 {
            s as u64
        } else {
            0
        }
    }

    /// 屏幕是否已锁定（CGSSessionScreenIsLocked）。
    pub fn screen_locked() -> bool {
        use core_foundation::base::{CFType, TCFType};
        use core_foundation::dictionary::CFDictionary;
        use core_foundation::number::CFNumber;
        use core_foundation::string::CFString;
        unsafe {
            let raw = CGSessionCopyCurrentDictionary();
            if raw.is_null() {
                return false;
            }
            let dict = CFDictionary::<CFString, CFType>::wrap_under_create_rule(raw as _);
            let key = CFString::from_static_string("CGSSessionScreenIsLocked");
            let Some(val) = dict.find(&key) else {
                return false;
            };
            if let Some(n) = val.downcast::<CFNumber>() {
                return n.to_i32().unwrap_or(0) != 0;
            }
            if let Some(b) = val.downcast::<core_foundation::boolean::CFBoolean>() {
                return bool::from(b);
            }
            false
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
    };

    pub fn os_backend() -> &'static str {
        "dpapi"
    }

    /// DPAPI（CurrentUser）加密任意字节；供保险库与通用密钥模块（secret.rs）共用。
    pub fn dpapi_protect(data: &[u8]) -> Result<Vec<u8>, String> {
        unsafe {
            let mut input = CRYPT_INTEGER_BLOB {
                cbData: data.len() as u32,
                pbData: data.as_ptr() as *mut u8,
            };
            let mut output = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            let ok = CryptProtectData(
                &mut input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut output,
            );
            if ok == 0 {
                return Err(format!(
                    "DPAPI 加密失败: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let out = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData as _);
            Ok(out)
        }
    }

    /// DPAPI（CurrentUser）解密；与 `dpapi_protect` 成对使用。
    pub fn dpapi_unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        unsafe {
            let mut input = CRYPT_INTEGER_BLOB {
                cbData: data.len() as u32,
                pbData: data.as_ptr() as *mut u8,
            };
            let mut output = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            let ok = CryptUnprotectData(
                &mut input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut output,
            );
            if ok == 0 {
                return Err(format!(
                    "DPAPI 解密失败: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let out = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData as _);
            Ok(out)
        }
    }

    /// Windows Hello 验证。返回：
    /// - `Ok(true)`：已通过验证；
    /// - `Ok(false)`：本机没有可用的验证器（例如未配置 PIN/指纹），调用方降级 DPAPI；
    /// - `Err`：用户取消或验证失败。
    fn hello_verify(reason: &str) -> Result<bool, String> {
        use windows::core::{factory, HSTRING};
        use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::WinRT::IUserConsentVerifierInterop;

        let hwnd = MAIN_HWND.load(Ordering::Relaxed);
        if hwnd == 0 {
            return Ok(false);
        }
        // 后台线程先初始化 COM（MTA）；已初始化则忽略返回值。
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let interop: IUserConsentVerifierInterop =
            match factory::<UserConsentVerifier, IUserConsentVerifierInterop>() {
                Ok(v) => v,
                Err(_) => return Ok(false),
            };
        let op: windows_future::IAsyncOperation<UserConsentVerificationResult> = unsafe {
            interop.RequestVerificationForWindowAsync::<windows_future::IAsyncOperation<UserConsentVerificationResult>>(
                HWND(hwnd as _),
                &HSTRING::from(reason),
            )
        }
        .map_err(|e| format!("Windows Hello 调用失败: {e}"))?;
        let res = op.join().map_err(|e| format!("Windows Hello 验证失败: {e}"))?;
        if res == UserConsentVerificationResult::Verified {
            Ok(true)
        } else {
            Err("Windows Hello 验证未通过或已取消".into())
        }
    }

    pub fn store_local_key(lk: &[u8]) -> Result<Vec<u8>, String> {
        // 令牌 = DPAPI 密文，由调用方写入 vault.db meta。
        dpapi_protect(lk)
    }

    pub fn load_local_key(token: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
        hello_verify("验证身份以解锁松针密码保险库")?;
        let raw = dpapi_unprotect(token)?;
        if raw.len() != 32 {
            return Err("DPAPI 密钥长度异常".into());
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&raw);
        Ok(key)
    }

    pub fn delete_local_key() {}

    /// 同步密钥 DPAPI 托管：不走 Windows Hello（同步须无感知后台运行），
    /// 密文 token 由调用方存本地 meta。保护级别与保险库 DEK 的 DPAPI
    /// 包裹同级，绑当前 Windows 用户。
    pub fn store_sync_key(key: &[u8]) -> Result<Vec<u8>, String> {
        dpapi_protect(key)
    }

    pub fn load_sync_key(token: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
        let raw = dpapi_unprotect(token)?;
        if raw.len() != 32 {
            return Err("DPAPI 同步密钥长度异常".into());
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&raw);
        Ok(key)
    }

    pub fn delete_sync_key() {}

    pub fn idle_seconds() -> u64 {
        use windows_sys::Win32::System::SystemInformation::GetTickCount;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        unsafe {
            let mut lii = LASTINPUTINFO {
                cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            if GetLastInputInfo(&mut lii) == 0 {
                return 0;
            }
            let now = GetTickCount();
            let elapsed_ms = now.wrapping_sub(lii.dwTime);
            (elapsed_ms / 1000) as u64
        }
    }

    pub fn screen_locked() -> bool {
        // Win32 没有像 macOS 那样稳定的「屏幕是否锁定」查询；锁屏后用户无输入，
        // 交给系统级空闲计时器兜底（达到自动锁定时间即锁定）。
        false
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::*;

    pub fn os_backend() -> &'static str {
        ""
    }
    pub fn store_local_key(_lk: &[u8]) -> Result<Vec<u8>, String> {
        Err("当前平台不支持系统钥匙串免密解锁".into())
    }
    pub fn load_local_key(_token: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
        Err("当前平台不支持系统钥匙串免密解锁".into())
    }
    pub fn delete_local_key() {}
    pub fn store_sync_key(_key: &[u8]) -> Result<Vec<u8>, String> {
        Err("当前平台不支持系统钥匙串免密同步".into())
    }
    pub fn load_sync_key(_token: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
        Err("当前平台不支持系统钥匙串免密同步".into())
    }
    pub fn delete_sync_key() {}
    pub fn idle_seconds() -> u64 {
        0
    }
    pub fn screen_locked() -> bool {
        false
    }
}

pub use imp::{
    delete_local_key, delete_sync_key, idle_seconds, load_local_key, load_sync_key, os_backend,
    screen_locked, store_local_key, store_sync_key,
};

/// 通用密钥模块（secret.rs）在 Windows 上复用同一套 DPAPI 加解密。
#[cfg(windows)]
pub use imp::{dpapi_protect, dpapi_unprotect};
