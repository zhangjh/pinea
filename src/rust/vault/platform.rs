//! 平台密钥托管与空闲检测：
//! - macOS：本地解锁密钥存入登录钥匙串，条目带 `kSecAccessControlUserPresence`
//!   访问控制，读取时由系统要求 Touch ID / 登录密码。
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
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password_options,
        AccessControlOptions, PasswordOptions,
    };

    const SERVICE: &str = "cn.zhangjh.pinea.vault";
    const ACCOUNT: &str = "local-wrap-key-v1";

    pub fn os_backend() -> &'static str {
        "keychain"
    }

    pub fn store_local_key(lk: &[u8]) -> Result<Vec<u8>, String> {
        // 先删掉旧条目再写入：带 access control 的条目不能原地更新。
        let _ = delete_generic_password(SERVICE, ACCOUNT);
        let mut opts = PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
        opts.set_access_control_options(AccessControlOptions::USER_PRESENCE);
        opts.set_label("松针密码保险库");
        opts.set_description("松针内置密码保险库的本地解锁密钥（受系统钥匙串与 Touch ID 保护）");
        set_generic_password_options(lk, opts).map_err(|e| format!("写入系统钥匙串失败: {e}"))?;
        // 钥匙串条目本身不需要额外 token。
        Ok(Vec::new())
    }

    pub fn load_local_key(_token: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
        // 读取时由条目的 access control 触发系统 Touch ID / 登录密码验证。
        let raw = get_generic_password(SERVICE, ACCOUNT)
            .map_err(|e| format!("读取系统钥匙串失败: {e}"))?;
        let mut key = Zeroizing::new([0u8; 32]);
        if raw.len() != 32 {
            return Err("系统钥匙串中的密钥长度异常".into());
        }
        key.copy_from_slice(&raw);
        Ok(key)
    }

    pub fn delete_local_key() {
        let _ = delete_generic_password(SERVICE, ACCOUNT);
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

    fn dpapi_protect(data: &[u8]) -> Result<Vec<u8>, String> {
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

    fn dpapi_unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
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
    pub fn idle_seconds() -> u64 {
        0
    }
    pub fn screen_locked() -> bool {
        false
    }
}

pub use imp::{
    delete_local_key, idle_seconds, load_local_key, os_backend, screen_locked, store_local_key,
};
