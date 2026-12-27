//! 保险库密码学原语：密钥派生、包裹加解密、恢复码、强密码生成、TOTP。
//!
//! 只使用成熟的 RustCrypto 实现（Argon2id / XChaCha20-Poly1305 / HMAC），
//! 不自研算法。所有函数都是纯函数，便于单测。

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

/// Argon2id 参数。数值与 `vault.db` 的 meta 一起落盘，以后调参不影响老库。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    /// 内存开销（KiB）
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        KdfParams {
            m_cost: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

pub const KEY_LEN: usize = 32;
pub const XNONCE_LEN: usize = 24;
pub const SALT_LEN: usize = 16;

pub fn random_bytes(len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    OsRng.fill_bytes(&mut buf);
    buf
}

pub fn random_key() -> Zeroizing<[u8; KEY_LEN]> {
    let mut k = Zeroizing::new([0u8; KEY_LEN]);
    OsRng.fill_bytes(k.as_mut());
    k
}

pub fn random_nonce() -> [u8; XNONCE_LEN] {
    let mut n = [0u8; XNONCE_LEN];
    OsRng.fill_bytes(&mut n);
    n
}

/// Argon2id 派生 32 字节密钥。
pub fn derive_key(password: &[u8], salt: &[u8], params: KdfParams) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    if salt.len() < 8 {
        return Err("KDF 盐长度不足".into());
    }
    let p = Params::new(params.m_cost, params.t_cost, params.p_cost, Some(KEY_LEN))
        .map_err(|e| format!("KDF 参数无效: {e}"))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, p);
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password, salt, out.as_mut())
        .map_err(|e| format!("密钥派生失败: {e}"))?;
    Ok(out)
}

/// 加密并返回 `nonce || ciphertext`。
pub fn seal(key: &[u8], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    assert_eq!(key.len(), KEY_LEN, "seal key must be 32 bytes");
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = random_nonce();
    let ct = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .expect("XChaCha20-Poly1305 encryption cannot fail for small payloads");
    let mut out = Vec::with_capacity(XNONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

/// 解密 `nonce || ciphertext`。
pub fn open(key: &[u8], aad: &[u8], blob: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != KEY_LEN {
        return Err("密钥长度异常".into());
    }
    if blob.len() <= XNONCE_LEN {
        return Err("密文损坏".into());
    }
    let (nonce, ct) = blob.split_at(XNONCE_LEN);
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload { msg: ct, aad },
        )
        .map_err(|_| "解密失败，密钥不正确或数据已损坏".to_string())
}

/// 恢复码：20 字节随机数 → base32（去掉 pad）→ 每 4 位分组。
/// 约 160 bit 熵，格式 `XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`。
pub fn generate_recovery_code() -> String {
    let raw = random_bytes(20);
    let enc = BASE32_NOPAD.encode(&raw);
    enc.as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("-")
}

/// 规范化用户输入的恢复码（忽略大小写、空格与连字符）。
pub fn normalize_recovery_code(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .flat_map(|c| c.to_uppercase())
        .collect()
}

/// 用恢复码派生包裹密钥；恢复码本身是高熵随机串，仍走 Argon2id 抵御离线暴力。
pub fn recovery_key(code: &str, salt: &[u8], params: KdfParams) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let norm = normalize_recovery_code(code);
    if norm.len() < 16 {
        return Err("恢复码格式不正确".into());
    }
    derive_key(norm.as_bytes(), salt, params)
}

// ---------------------------------------------------------------------------
// 强密码生成
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct GenOptions {
    pub length: usize,
    pub upper: bool,
    pub lower: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for GenOptions {
    fn default() -> Self {
        GenOptions {
            length: 20,
            upper: true,
            lower: true,
            digits: true,
            symbols: true,
        }
    }
}

const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.?/";
const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
const DIGITS: &[u8] = b"23456789";

/// 使用 OS 随机源生成强密码；至少包含每个选中的字符类别各一个，并整体洗牌。
pub fn generate_password(opts: &GenOptions) -> Result<String, String> {
    let len = opts.length.clamp(8, 128);
    let mut pools: Vec<&[u8]> = Vec::new();
    if opts.upper {
        pools.push(UPPER);
    }
    if opts.lower {
        pools.push(LOWER);
    }
    if opts.digits {
        pools.push(DIGITS);
    }
    if opts.symbols {
        pools.push(SYMBOLS);
    }
    if pools.is_empty() {
        return Err("至少选择一种字符类型".into());
    }
    let mut all: Vec<u8> = pools.iter().flat_map(|p| p.iter().copied()).collect();
    let mut chars: Vec<u8> = Vec::with_capacity(len);
    for pool in &pools {
        let idx = OsRng.next_u32() as usize % pool.len();
        chars.push(pool[idx]);
    }
    while chars.len() < len {
        let idx = OsRng.next_u32() as usize % all.len();
        chars.push(all[idx]);
    }
    // Fisher–Yates 洗牌
    for i in (1..chars.len()).rev() {
        let j = OsRng.next_u32() as usize % (i + 1);
        chars.swap(i, j);
    }
    // 维持 all 可变仅用于避免未来警告
    all.clear();
    String::from_utf8(chars).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// TOTP (RFC 6238 / RFC 4226)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtpSpec {
    pub secret: Vec<u8>,
    pub digits: u32,
    pub period: u64,
    /// "SHA1" | "SHA256" | "SHA512"
    pub algorithm: String,
    pub issuer: String,
    pub account: String,
}

/// 解析 otpauth:// URI 或裸 base32 密钥。
pub fn parse_otpauth(input: &str) -> Result<OtpSpec, String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err("TOTP 密钥为空".into());
    }
    let mut spec = OtpSpec {
        secret: Vec::new(),
        digits: 6,
        period: 30,
        algorithm: "SHA1".into(),
        issuer: String::new(),
        account: String::new(),
    };
    if raw.to_ascii_lowercase().starts_with("otpauth://") {
        let u = url::Url::parse(raw).map_err(|e| format!("otpauth 地址无效: {e}"))?;
        let kind = u.host_str().unwrap_or("");
        if kind != "totp" {
            return Err("仅支持 TOTP（基于时间）验证码".into());
        }
        let path = u.path().trim_matches('/');
        if let Some((iss, acc)) = path.split_once(':') {
            if spec.issuer.is_empty() {
                spec.issuer = iss.trim().to_string();
            }
            spec.account = acc.trim().to_string();
        } else {
            spec.account = path.to_string();
        }
        let mut secret = String::new();
        for (k, v) in u.query_pairs() {
            match k.as_ref() {
                "secret" => secret = v.to_string(),
                "digits" => {
                    if let Ok(d) = v.parse::<u32>() {
                        if (6..=10).contains(&d) {
                            spec.digits = d;
                        }
                    }
                }
                "period" => {
                    if let Ok(p) = v.parse::<u64>() {
                        if p >= 5 && p <= 300 {
                            spec.period = p;
                        }
                    }
                }
                "algorithm" => {
                    let a = v.to_ascii_uppercase();
                    if a == "SHA1" || a == "SHA256" || a == "SHA512" {
                        spec.algorithm = a;
                    }
                }
                "issuer" => {
                    if !v.is_empty() {
                        spec.issuer = v.to_string();
                    }
                }
                _ => {}
            }
        }
        if secret.is_empty() {
            return Err("otpauth 地址缺少 secret".into());
        }
        spec.secret = decode_base32_secret(&secret)?;
    } else {
        spec.secret = decode_base32_secret(raw)?;
    }
    Ok(spec)
}

fn decode_base32_secret(s: &str) -> Result<Vec<u8>, String> {
    let norm: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
        .flat_map(|c| c.to_uppercase())
        .collect();
    if norm.is_empty() {
        return Err("TOTP 密钥为空".into());
    }
    BASE32_NOPAD
        .decode(norm.as_bytes())
        .map_err(|_| "TOTP 密钥不是有效的 Base32".to_string())
}

fn hotp(secret: &[u8], counter: u64, digits: u32, algorithm: &str) -> String {
    let msg = counter.to_be_bytes();
    let digest: Vec<u8> = match algorithm {
        "SHA256" => {
            let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("any key size");
            mac.update(&msg);
            mac.finalize().into_bytes().to_vec()
        }
        "SHA512" => {
            let mut mac = <Hmac<Sha512> as Mac>::new_from_slice(secret).expect("any key size");
            mac.update(&msg);
            mac.finalize().into_bytes().to_vec()
        }
        _ => {
            let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(secret).expect("any key size");
            mac.update(&msg);
            mac.finalize().into_bytes().to_vec()
        }
    };
    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let bin = ((digest[offset] as u32 & 0x7f) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | (digest[offset + 3] as u32);
    let digits = digits.clamp(6, 10);
    let modulo = 10u32.pow(digits);
    format!("{:0width$}", bin % modulo, width = digits as usize)
}

/// 生成当前 TOTP：返回（验证码, 剩余秒数, 周期）。
pub fn totp_now(input: &str, unix_secs: u64) -> Result<(String, u64, u64), String> {
    let spec = parse_otpauth(input)?;
    let period = spec.period.max(1);
    let counter = unix_secs / period;
    let code = hotp(&spec.secret, counter, spec.digits, &spec.algorithm);
    let remaining = period - (unix_secs % period);
    Ok((code, remaining, period))
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_roundtrip_and_aad_binding() {
        let key = random_key();
        let ct = seal(key.as_ref(), b"aad-1", b"secret-password");
        assert_eq!(open(key.as_ref(), b"aad-1", &ct).unwrap(), b"secret-password");
        assert!(open(key.as_ref(), b"aad-2", &ct).is_err());
        let other = random_key();
        assert!(open(other.as_ref(), b"aad-1", &ct).is_err());
    }

    #[test]
    fn argon2_derivation_is_deterministic_and_salted() {
        let p = KdfParams {
            m_cost: 8 * 1024,
            t_cost: 1,
            p_cost: 1,
        };
        let salt = random_bytes(SALT_LEN);
        let a = derive_key(b"hunter2", &salt, p).unwrap();
        let b = derive_key(b"hunter2", &salt, p).unwrap();
        assert_eq!(a.as_ref(), b.as_ref());
        let c = derive_key(b"hunter3", &salt, p).unwrap();
        assert_ne!(a.as_ref(), c.as_ref());
    }

    #[test]
    fn recovery_code_format_and_normalization() {
        let code = generate_recovery_code();
        assert_eq!(code.len(), 8 * 4 + 7);
        let norm = normalize_recovery_code(&code.to_lowercase().replace('-', " "));
        assert_eq!(norm.len(), 32);
        assert_eq!(normalize_recovery_code(&code), norm);
    }

    #[test]
    fn password_generator_respects_classes_and_length() {
        let opts = GenOptions {
            length: 24,
            upper: true,
            lower: true,
            digits: true,
            symbols: true,
        };
        for _ in 0..20 {
            let pw = generate_password(&opts).unwrap();
            assert_eq!(pw.len(), 24);
            assert!(pw.chars().any(|c| c.is_ascii_uppercase()));
            assert!(pw.chars().any(|c| c.is_ascii_lowercase()));
            assert!(pw.chars().any(|c| c.is_ascii_digit()));
            assert!(pw.chars().any(|c| !c.is_ascii_alphanumeric()));
        }
        let only_digits = GenOptions {
            length: 12,
            upper: false,
            lower: false,
            digits: true,
            symbols: false,
        };
        let pw = generate_password(&only_digits).unwrap();
        assert!(pw.chars().all(|c| c.is_ascii_digit()));
        let none = GenOptions {
            length: 12,
            upper: false,
            lower: false,
            digits: false,
            symbols: false,
        };
        assert!(generate_password(&none).is_err());
    }

    #[test]
    fn totp_matches_rfc6238_vectors() {
        // RFC 6238 附录 B：SHA1 种子 "12345678901234567890"，6 位
        let secret = BASE32_NOPAD.encode(b"12345678901234567890");
        let spec = parse_otpauth(&secret).unwrap();
        assert_eq!(spec.digits, 6);
        assert_eq!(spec.period, 30);
        // T=59 → 94287082 (8 位)；6 位取模为 287082
        assert_eq!(
            totp_now(&secret, 59).unwrap().0,
            "287082".to_string()
        );
        assert_eq!(totp_now(&secret, 1111111109).unwrap().0, "081804");
    }

    #[test]
    fn parse_otpauth_uri() {
        let uri = "otpauth://totp/GitHub:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=GitHub&digits=8&period=60&algorithm=SHA256";
        let spec = parse_otpauth(uri).unwrap();
        assert_eq!(spec.digits, 8);
        assert_eq!(spec.period, 60);
        assert_eq!(spec.algorithm, "SHA256");
        assert_eq!(spec.issuer, "GitHub");
        assert!(spec.account.contains("alice"));
        assert!(!spec.secret.is_empty());
    }
}
