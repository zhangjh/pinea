//! 密码导入导出：
//! - 导入 Chrome / Bitwarden / 1Password 导出文件（CSV，Bitwarden 另支持未加密 JSON）
//! - 松针自有加密备份（口令 Argon2id 派生，XChaCha20-Poly1305 整体加密）
//!
//! 解析器容错优先：列名大小写、别名、BOM、CRLF 都兼容；单条无效记录跳过并
//! 在报告中说明，不中断整批导入。

use crate::vault::crypto::{derive_key, open, seal, KdfParams, SALT_LEN};
use base64::Engine as _;
use serde::{Deserialize, Serialize};

const AAD_EXPORT: &[u8] = b"pinea-vault:export:v1";

#[derive(Serialize, Clone, Debug)]
pub struct ImportReport {
    pub source: String,
    pub imported: usize,
    pub updated: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ImportEntry {
    pub domain: String,
    pub url: String,
    pub title: String,
    pub username: String,
    pub password: String,
    pub totp: String,
    pub notes: String,
}

#[derive(Clone, Debug)]
pub struct ParsedImport {
    pub source: String,
    pub entries: Vec<ImportEntry>,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PlainExportEntry {
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub totp: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize)]
struct ExportEnvelope {
    format: String,
    version: u32,
    kdf: ExportKdf,
    blob: String,
}

#[derive(Serialize, Deserialize)]
struct ExportKdf {
    salt: String,
    m: u32,
    t: u32,
    p: u32,
}

#[derive(Serialize, Deserialize)]
struct ExportInner {
    entries: Vec<PlainExportEntry>,
}

fn b64(v: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v)
}

fn b64d(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|e| format!("备份文件格式错误: {e}"))
}

/// 生成松针加密备份（JSON 文本）。口令至少 8 个字符。
pub fn export_encrypted(entries: &[PlainExportEntry], passphrase: &str) -> Result<String, String> {
    if passphrase.chars().count() < 8 {
        return Err("导出密码至少 8 个字符".into());
    }
    let params = KdfParams::default();
    let salt = crate::vault::crypto::random_bytes(SALT_LEN);
    let key = derive_key(passphrase.as_bytes(), &salt, params)?;
    let inner = ExportInner {
        entries: entries.to_vec(),
    };
    let plain = serde_json::to_vec(&inner).map_err(|e| e.to_string())?;
    let blob = seal(key.as_ref(), AAD_EXPORT, &plain);
    let env = ExportEnvelope {
        format: "pinea-vault-export".into(),
        version: 1,
        kdf: ExportKdf {
            salt: b64(&salt),
            m: params.m_cost,
            t: params.t_cost,
            p: params.p_cost,
        },
        blob: b64(&blob),
    };
    serde_json::to_string_pretty(&env).map_err(|e| e.to_string())
}

fn parse_encrypted_export(v: &serde_json::Value, passphrase: Option<&str>) -> Result<ParsedImport, String> {
    let env: ExportEnvelope =
        serde_json::from_value(v.clone()).map_err(|e| format!("备份文件格式无效: {e}"))?;
    let pass = passphrase
        .filter(|p| !p.is_empty())
        .ok_or_else(|| "这是加密备份，需要输入导出密码".to_string())?;
    let salt = b64d(&env.kdf.salt)?;
    let params = KdfParams {
        m_cost: env.kdf.m,
        t_cost: env.kdf.t,
        p_cost: env.kdf.p,
    };
    let key = derive_key(pass.as_bytes(), &salt, params)?;
    let blob = b64d(&env.blob)?;
    let plain = open(key.as_ref(), AAD_EXPORT, &blob).map_err(|_| "导出密码不正确或备份已损坏".to_string())?;
    let inner: ExportInner =
        serde_json::from_slice(&plain).map_err(|e| format!("备份内容无效: {e}"))?;
    let entries = inner
        .entries
        .into_iter()
        .map(|e| ImportEntry {
            domain: e.domain,
            url: e.url,
            title: e.title,
            username: e.username,
            password: e.password,
            totp: e.totp,
            notes: e.notes,
        })
        .collect();
    Ok(ParsedImport {
        source: "松针加密备份".into(),
        entries,
        skipped: 0,
        warnings: Vec::new(),
    })
}

fn parse_bitwarden_json(v: &serde_json::Value) -> Result<ParsedImport, String> {
    if v.get("encrypted").and_then(|x| x.as_bool()) == Some(true) {
        return Err("不支持加密的 Bitwarden JSON，请在 Bitwarden 中导出未加密 JSON 或改用 CSV".into());
    }
    let items = v
        .get("items")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "Bitwarden JSON 缺少 items".to_string())?;
    let mut entries = Vec::new();
    let mut skipped = 0usize;
    let mut warnings = Vec::new();
    for it in items {
        let ty = it.get("type").and_then(|x| x.as_i64()).unwrap_or(0);
        if ty != 1 {
            skipped += 1;
            continue;
        }
        let name = it.get("name").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let notes = it.get("notes").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let Some(login) = it.get("login") else {
            skipped += 1;
            continue;
        };
        let username = login
            .get("username")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let password = login
            .get("password")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let totp = login.get("totp").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let uri = login
            .get("uris")
            .and_then(|x| x.as_array())
            .and_then(|arr| {
                arr.iter()
                    .filter_map(|u| u.get("uri").and_then(|s| s.as_str()))
                    .find(|s| !s.trim().is_empty())
            })
            .unwrap_or("")
            .trim()
            .to_string();
        if password.is_empty() && totp.is_empty() {
            skipped += 1;
            continue;
        }
        if uri.is_empty() {
            skipped += 1;
            if warnings.len() < 20 {
                warnings.push(format!("「{}」缺少网址，已跳过", name));
            }
            continue;
        }
        entries.push(ImportEntry {
            domain: uri.clone(),
            url: uri,
            title: name,
            username,
            password,
            totp,
            notes,
        });
    }
    Ok(ParsedImport {
        source: "Bitwarden JSON".into(),
        entries,
        skipped,
        warnings,
    })
}

/// 通用 CSV 解析，支持引号内逗号/换行与双引号转义。
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else {
            match c {
                '"' if cur.is_empty() => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut cur));
                }
                '\r' => {}
                '\n' => {
                    row.push(std::mem::take(&mut cur));
                    if row.iter().any(|s| !s.trim().is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                _ => cur.push(c),
            }
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(cur);
        if row.iter().any(|s| !s.trim().is_empty()) {
            rows.push(row);
        }
    }
    rows
}

fn norm_header(s: &str) -> String {
    s.trim()
        .trim_start_matches('\u{feff}')
        .to_ascii_lowercase()
        .replace(' ', "_")
}

fn find_col(headers: &[String], names: &[&str]) -> Option<usize> {
    headers
        .iter()
        .position(|h| names.iter().any(|n| h == n))
}

fn cell<'a>(row: &'a [String], idx: Option<usize>) -> &'a str {
    idx.and_then(|i| row.get(i))
        .map(|s| s.trim())
        .unwrap_or("")
}

fn parse_csv_import(text: &str) -> Result<ParsedImport, String> {
    let rows = parse_csv(text);
    if rows.is_empty() {
        return Err("导入文件为空".into());
    }
    let headers: Vec<String> = rows[0].iter().map(|s| norm_header(s)).collect();

    let is_bitwarden = find_col(&headers, &["login_uri", "login_username", "login_password"]).is_some();
    let is_one_password = !is_bitwarden
        && find_col(&headers, &["title", "website", "otpauth", "one-time_password"]).is_some();
    let source = if is_bitwarden {
        "Bitwarden CSV"
    } else if is_one_password {
        "1Password CSV"
    } else if find_col(&headers, &["name"]).is_some() {
        "Chrome CSV"
    } else {
        "通用 CSV"
    };

    let (url_col, user_col, pass_col, title_col, totp_col, notes_col, type_col) = if is_bitwarden {
        (
            find_col(&headers, &["login_uri", "url"]),
            find_col(&headers, &["login_username", "username"]),
            find_col(&headers, &["login_password", "password"]),
            find_col(&headers, &["name"]),
            find_col(&headers, &["login_totp", "totp"]),
            find_col(&headers, &["notes", "note"]),
            find_col(&headers, &["type"]),
        )
    } else if is_one_password {
        (
            find_col(&headers, &["website", "url", "login_uri"]),
            find_col(&headers, &["username", "login_username"]),
            find_col(&headers, &["password", "login_password"]),
            find_col(&headers, &["title", "name"]),
            find_col(&headers, &["otpauth", "otp", "totp", "one-time_password"]),
            find_col(&headers, &["notes", "note"]),
            None,
        )
    } else {
        (
            find_col(&headers, &["url", "website"]),
            find_col(&headers, &["username", "login"]),
            find_col(&headers, &["password"]),
            find_col(&headers, &["name", "title"]),
            find_col(&headers, &["otpauth", "totp", "otp", "login_totp"]),
            find_col(&headers, &["note", "notes"]),
            find_col(&headers, &["type"]),
        )
    };

    if url_col.is_none() || pass_col.is_none() {
        return Err(format!(
            "无法识别 {source} 的列名（需要网址与密码列），请确认是浏览器/密码管理器导出的 CSV"
        ));
    }

    let mut entries = Vec::new();
    let mut skipped = 0usize;
    let mut warnings = Vec::new();
    for (ri, row) in rows.iter().enumerate().skip(1) {
        if is_bitwarden {
            let ty = cell(row, type_col);
            if !ty.is_empty() && !ty.eq_ignore_ascii_case("login") && ty != "1" {
                skipped += 1;
                continue;
            }
        }
        let url = cell(row, url_col);
        let username = cell(row, user_col).to_string();
        let password = cell(row, pass_col).to_string();
        let totp = cell(row, totp_col).to_string();
        let title = cell(row, title_col).to_string();
        let notes = cell(row, notes_col).to_string();
        if url.is_empty() && password.is_empty() && totp.is_empty() {
            continue;
        }
        if url.is_empty() {
            skipped += 1;
            if warnings.len() < 20 {
                warnings.push(format!("第 {} 行缺少网址，已跳过", ri + 1));
            }
            continue;
        }
        if password.is_empty() && totp.is_empty() {
            skipped += 1;
            continue;
        }
        entries.push(ImportEntry {
            domain: url.to_string(),
            url: url.to_string(),
            title,
            username,
            password,
            totp,
            notes,
        });
    }
    Ok(ParsedImport {
        source: source.into(),
        entries,
        skipped,
        warnings,
    })
}

/// 统一入口：自动识别松针加密备份、Bitwarden JSON、Chrome/Bitwarden/1Password CSV。
pub fn parse_import(content: &str, passphrase: Option<&str>) -> Result<ParsedImport, String> {
    let text = content.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err("导入内容为空".into());
    }
    if text.starts_with('{') || text.starts_with('[') {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("JSON 解析失败: {e}"))?;
        if v.get("format").and_then(|x| x.as_str()) == Some("pinea-vault-export") {
            return parse_encrypted_export(&v, passphrase);
        }
        if v.get("items").is_some() {
            return parse_bitwarden_json(&v);
        }
        return Err("无法识别的 JSON 密码文件（支持松针加密备份与 Bitwarden 未加密 JSON）".into());
    }
    parse_csv_import(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_handles_quotes_commas_and_newlines() {
        let text = "name,url,username,password,note\r\n\"My, Site\",https://example.com/login,alice,\"p\"\"ass,1\",\"line1\nline2\"\r\n";
        let rows = parse_csv(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][0], "My, Site");
        assert_eq!(rows[1][3], "p\"ass,1");
        assert_eq!(rows[1][4], "line1\nline2");
    }

    #[test]
    fn parses_chrome_csv() {
        let text = "\u{feff}name,url,username,password,note\nGitHub,https://github.com/login,alice,s3cret,my note\nNoPass,https://x.com,u,,skip me\n";
        let p = parse_import(text, None).unwrap();
        assert_eq!(p.source, "Chrome CSV");
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].username, "alice");
        assert_eq!(p.entries[0].password, "s3cret");
        assert_eq!(p.entries[0].notes, "my note");
        assert_eq!(p.skipped, 1);
    }

    #[test]
    fn parses_bitwarden_csv_and_json() {
        let csv = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,0,login,GitHub,,,0,https://github.com,alice,pw,otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP\n,0,note,My note,,,0,,,,,\n";
        let p = parse_import(csv, None).unwrap();
        assert_eq!(p.source, "Bitwarden CSV");
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].totp, "otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP");
        assert_eq!(p.skipped, 1);

        let json = r#"{
            "encrypted": false,
            "items": [
                {"type": 1, "name": "Example", "notes": "n",
                 "login": {"uris": [{"uri": "https://example.com"}], "username": "bob", "password": "pw2", "totp": "JBSWY3DPEHPK3PXP"}},
                {"type": 2, "name": "note"}
            ]
        }"#;
        let p = parse_import(json, None).unwrap();
        assert_eq!(p.source, "Bitwarden JSON");
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].password, "pw2");
        assert_eq!(p.entries[0].totp, "JBSWY3DPEHPK3PXP");

        let enc = r#"{"encrypted": true, "items": []}"#;
        assert!(parse_import(enc, None).is_err());
    }

    #[test]
    fn parses_one_password_csv() {
        let csv = "Title,Website,Username,Password,OTPAuth,Notes\nMail,https://mail.example.com,bob,pw3,otpauth://totp/Mail:bob?secret=JBSWY3DPEHPK3PXP,hello\n";
        let p = parse_import(csv, None).unwrap();
        assert_eq!(p.source, "1Password CSV");
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].title, "Mail");
        assert_eq!(p.entries[0].domain, "https://mail.example.com");
        assert_eq!(p.entries[0].totp, "otpauth://totp/Mail:bob?secret=JBSWY3DPEHPK3PXP");
    }

    #[test]
    fn encrypted_export_roundtrip_and_wrong_passphrase() {
        let entries = vec![PlainExportEntry {
            domain: "example.com".into(),
            url: "https://example.com".into(),
            title: "Example".into(),
            username: "alice".into(),
            password: "pw".into(),
            totp: "JBSWY3DPEHPK3PXP".into(),
            notes: "n".into(),
            created_at: 1,
            updated_at: 2,
        }];
        let text = export_encrypted(&entries, "export-pass-1").unwrap();
        assert!(!text.contains("\"pw\""));
        assert!(parse_import(&text, None).is_err());
        assert!(parse_import(&text, Some("wrong-pass")).is_err());
        let parsed = parse_import(&text, Some("export-pass-1")).unwrap();
        assert_eq!(parsed.source, "松针加密备份");
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].password, "pw");
        assert_eq!(parsed.entries[0].totp, "JBSWY3DPEHPK3PXP");
    }
}
