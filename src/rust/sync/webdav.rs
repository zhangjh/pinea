//! Minimal WebDAV client for sync storage (PROPFIND/GET/PUT/DELETE/MKCOL).
//!
//! Only what the sync engine needs: list a collection, read/write/delete
//! files, create the sync folder. Basic auth is what 坚果云 (app password)
//! and Nextcloud expect; Digest is implemented for servers that require it
//! (some NAS / Apache setups). No account system on our side: credentials
//! belong to the user's own storage.

use std::time::Duration;

#[derive(Clone, Debug)]
pub struct DavConfig {
    /// Collection URL, e.g. https://dav.jianguoyun.com/dav/ or
    /// https://cloud.example.com/remote.php/dav/files/user/
    pub base_url: String,
    pub username: String,
    pub password: String,
}

pub struct DavClient {
    cfg: DavConfig,
}

fn b64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

impl DavClient {
    pub fn new(cfg: DavConfig) -> Self {
        DavClient { cfg }
    }

    fn url_for(&self, path: &str) -> String {
        let base = self.cfg.base_url.trim_end_matches('/');
        if path.is_empty() {
            format!("{base}/")
        } else {
            format!("{base}/{}", path.trim_start_matches('/'))
        }
    }

    /// One request with auth. On 401 with a Digest challenge, retry once
    /// with a computed Digest response.
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), String> {
        let url = self.url_for(path);
        let basic = format!(
            "Basic {}",
            b64_encode(format!("{}:{}", self.cfg.username, self.cfg.password).as_bytes())
        );
        let (status, resp_headers, resp_body) =
            self.raw(method, &url, body, headers, Some(&basic))?;
        if status != 401 {
            return Ok((status, resp_body));
        }
        let challenge = resp_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("www-authenticate"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        if !challenge.to_ascii_lowercase().starts_with("digest") {
            return Ok((status, resp_body));
        }
        let uri = url_path(&url);
        let auth = digest_authorization(
            &challenge,
            method,
            &uri,
            &self.cfg.username,
            &self.cfg.password,
        )
        .ok_or_else(|| "服务器要求 Digest 认证但挑战格式无法解析".to_string())?;
        let (status, _, resp_body) = self.raw(method, &url, body, headers, Some(&auth))?;
        Ok((status, resp_body))
    }

    fn raw(
        &self,
        method: &str,
        url: &str,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
        auth: Option<&str>,
    ) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
        // Follow redirects (trailing-slash 301s are common on WebDAV
        // servers); method and body are preserved.
        let mut current = url.to_string();
        for _ in 0..5 {
            let (status, resp_headers, resp_body) =
                http_once(method, &current, body, headers, auth)?;
            if [301, 302, 307, 308].contains(&status) {
                if let Some(loc) = resp_headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                    .map(|(_, v)| v.clone())
                {
                    current = resolve_redirect(&current, &loc);
                    continue;
                }
            }
            return Ok((status, resp_headers, resp_body));
        }
        Err("WebDAV 重定向次数过多".into())
    }

    /// Verify credentials + collection reachability (PROPFIND Depth: 0).
    pub fn test_connection(&self) -> Result<(), String> {
        let (status, _) = self.request(
            "PROPFIND",
            "",
            Some(b"<?xml version=\"1.0\"?><propfind xmlns=\"DAV:\"><prop><resourcetype/></prop></propfind>"),
            &[("Depth", "0"), ("Content-Type", "application/xml")],
        )?;
        match status {
            200..=299 => Ok(()),
            401 | 403 => Err("WebDAV 认证失败，请检查账号与应用密码".into()),
            404 => Err("WebDAV 地址不存在，请检查服务器地址".into()),
            s => Err(format!("WebDAV 连接失败（HTTP {s}）")),
        }
    }

    /// Create a collection. 405 means "already exists" on some servers, but
    /// also "method not allowed here" (e.g. a NAS root that only exposes
    /// mount points) on others — verify with PROPFIND before trusting it.
    pub fn mkcol(&self, path: &str) -> Result<(), String> {
        let (status, _) = self.request("MKCOL", path, None, &[])?;
        match status {
            200..=299 | 301 => Ok(()),
            401 => Err("WebDAV 认证失败，请检查账号与应用密码".into()),
            403 => Err(
                "服务端拒绝创建同步目录（HTTP 403）：请确认 WebDAV 地址指向可写目录，\
                 NAS 请填写挂载点路径（如 https://host/dav/挂载名/）而非根路径"
                    .into(),
            ),
            404 | 409 => Err(
                "创建同步目录失败：WebDAV 地址指向的目录不存在，\
                 请检查地址是否完整（NAS 需填写到挂载点）"
                    .into(),
            ),
            405 => {
                if self.is_collection(path)? {
                    Ok(())
                } else {
                    Err(
                        "无法创建同步目录：WebDAV 地址指向的位置不可写或不允许建目录。\
                         请填写已存在的可写目录（NAS 请填到挂载点，如 https://host/dav/挂载名/），\
                         不要使用 WebDAV 根路径"
                            .into(),
                    )
                }
            }
            s => Err(format!("创建同步目录失败（HTTP {s}）")),
        }
    }

    /// PROPFIND Depth: 0 — 判断集合是否存在（用于消解 405 的二义性）。
    fn is_collection(&self, path: &str) -> Result<bool, String> {
        let (status, _) = self.request(
            "PROPFIND",
            path,
            Some(b"<?xml version=\"1.0\"?><propfind xmlns=\"DAV:\"><prop><resourcetype/></prop></propfind>"),
            &[("Depth", "0"), ("Content-Type", "application/xml")],
        )?;
        match status {
            200..=299 => Ok(true),
            404 => Ok(false),
            401 | 403 => Err("WebDAV 认证失败，请检查账号与应用密码".into()),
            s => Err(format!("检查同步目录失败（HTTP {s}）")),
        }
    }

    /// List file names directly under `path` (Depth: 1).
    pub fn list(&self, path: &str) -> Result<Vec<String>, String> {
        let (status, body) = self.request(
            "PROPFIND",
            path,
            Some(b"<?xml version=\"1.0\"?><propfind xmlns=\"DAV:\"><prop><resourcetype/></prop></propfind>"),
            &[("Depth", "1"), ("Content-Type", "application/xml")],
        )?;
        if status == 404 {
            return Ok(Vec::new());
        }
        if status != 207 && !(200..300).contains(&status) {
            return Err(format!("列出同步文件失败（HTTP {status}）"));
        }
        Ok(parse_propfind_names(&String::from_utf8_lossy(&body), path))
    }

    pub fn get(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let (status, body) = self.request("GET", path, None, &[])?;
        match status {
            200..=299 => Ok(Some(body)),
            404 => Ok(None),
            401 | 403 => Err("WebDAV 认证失败，请检查账号与应用密码".into()),
            s => Err(format!("下载同步文件失败（HTTP {s}）")),
        }
    }

    pub fn put(&self, path: &str, data: &[u8]) -> Result<(), String> {
        let (status, _) = self.request(
            "PUT",
            path,
            Some(data),
            &[("Content-Type", "application/octet-stream")],
        )?;
        match status {
            200..=299 => Ok(()),
            401 | 403 => Err("WebDAV 认证失败，请检查账号与应用密码".into()),
            404 => Err("上传同步文件失败（HTTP 404）：目标目录不存在，请检查 WebDAV 地址是否指向可写目录".into()),
            507 => Err("WebDAV 存储空间不足".into()),
            s => Err(format!("上传同步文件失败（HTTP {s}）")),
        }
    }

    pub fn delete(&self, path: &str) -> Result<(), String> {
        let (status, _) = self.request("DELETE", path, None, &[])?;
        match status {
            200..=299 | 404 => Ok(()),
            s => Err(format!("删除同步文件失败（HTTP {s}）")),
        }
    }
}

fn url_path(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => {
            let mut p = u.path().to_string();
            if let Some(q) = u.query() {
                p.push('?');
                p.push_str(q);
            }
            p
        }
        Err(_) => "/".to_string(),
    }
}

/// Extract child names from a PROPFIND multistatus body. Hrefs may be
/// absolute URLs or paths, percent-encoded; collections end with '/'.
pub fn parse_propfind_names(xml: &str, _dir: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<href>").or_else(|| rest.find("<D:href>")).or_else(|| rest.find("<d:href>")) {
        let after = &rest[start..];
        let Some(gt) = after.find('>') else { break };
        let inner = &after[gt + 1..];
        let Some(lt) = inner.find('<') else { break };
        let href = inner[..lt].trim().to_string();
        rest = &inner[lt..];
        let decoded = percent_decode(&href);
        let trimmed = decoded.trim_end_matches('/');
        if let Some(name) = trimmed.rsplit('/').next() {
            if !name.is_empty() && !names.contains(&name.to_string()) {
                names.push(name.to_string());
            }
        }
    }
    names
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Build a Digest Authorization header (RFC 7616, MD5, qop=auth when offered).
pub fn digest_authorization(
    challenge: &str,
    method: &str,
    uri: &str,
    username: &str,
    password: &str,
) -> Option<String> {
    let params = parse_auth_params(challenge);
    let realm = params.get("realm")?;
    let nonce = params.get("nonce")?;
    let qop = params.get("qop").map(|q| {
        if q.split(',').any(|p| p.trim() == "auth") {
            "auth"
        } else {
            q.trim()
        }
    });
    let ha1 = md5_hex(format!("{username}:{realm}:{password}").as_bytes());
    let ha2 = md5_hex(format!("{method}:{uri}").as_bytes());
    let cnonce = "pinea-sync";
    let nc = "00000001";
    let response = match qop {
        Some(q) => md5_hex(format!("{ha1}:{nonce}:{nc}:{cnonce}:{q}:{ha2}").as_bytes()),
        None => md5_hex(format!("{ha1}:{nonce}:{ha2}").as_bytes()),
    };
    let mut out = format!(
        "Digest username=\"{username}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\", response=\"{response}\""
    );
    if let Some(q) = qop {
        out.push_str(&format!(", qop={q}, nc={nc}, cnonce=\"{cnonce}\""));
    }
    if let Some(opaque) = params.get("opaque") {
        out.push_str(&format!(", opaque=\"{opaque}\""));
    }
    Some(out)
}

fn parse_auth_params(challenge: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let body = challenge
        .trim()
        .strip_prefix("Digest")
        .or_else(|| challenge.trim().strip_prefix("digest"))
        .unwrap_or(challenge)
        .trim();
    for part in split_quoted(body) {
        if let Some((k, v)) = part.split_once('=') {
            map.insert(
                k.trim().to_ascii_lowercase(),
                v.trim().trim_matches('"').to_string(),
            );
        }
    }
    map
}

fn split_quoted(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for c in s.chars() {
        match c {
            '"' => {
                in_q = !in_q;
                cur.push(c);
            }
            ',' if !in_q => {
                parts.push(cur.clone());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    parts
}

pub fn md5_hex(data: &[u8]) -> String {
    md5(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Minimal MD5 (RFC 1321) — only for Digest auth, not for security storage.
pub fn md5(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = f
                .wrapping_add(a)
                .wrapping_add(K[i])
                .wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(tmp.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}


fn resolve_redirect(base: &str, loc: &str) -> String {
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return loc.to_string();
    }
    if let Ok(b) = url::Url::parse(base) {
        if let Ok(joined) = b.join(loc) {
            return joined.to_string();
        }
    }
    loc.to_string()
}

/// One HTTP/1.1 request over TCP or rustls TLS. Handles Content-Length
/// and chunked responses; Connection: close keeps parsing simple.
fn http_once(
    method: &str,
    url: &str,
    body: Option<&[u8]>,
    headers: &[(&str, &str)],
    auth: Option<&str>,
) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    use std::io::{Read, Write};
    let parsed = url::Url::parse(url).map_err(|e| format!("WebDAV 地址无效: {e}"))?;
    let https = match parsed.scheme() {
        "https" => true,
        "http" => false,
        other => return Err(format!("不支持的 WebDAV 协议: {other}")),
    };
    let host = parsed
        .host_str()
        .ok_or_else(|| "WebDAV 地址缺少主机名".to_string())?
        .to_string();
    let port = parsed.port().unwrap_or(if https { 443 } else { 80 });
    let mut path = parsed.path().to_string();
    if path.is_empty() {
        path = "/".into();
    }
    if let Some(q) = parsed.query() {
        path.push('?');
        path.push_str(q);
    }
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Pinea-Sync/1\r\nConnection: close\r\n"
    );
    if let Some(a) = auth {
        req.push_str(&format!("Authorization: {a}\r\n"));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    let body = body.unwrap_or(&[]);
    req.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));

    let addr = format!("{host}:{port}");
    let mut tcp = std::net::TcpStream::connect(&addr)
        .map_err(|e| format!("无法连接 WebDAV 服务器 {addr}: {e}"))?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(30)));
    let mut raw_resp: Vec<u8> = Vec::new();
    if https {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        // rustls 0.23.48+ 将 ring provider 标为 deprecated（不支持后量子算法）；
        // 本项目仍锁定 ring（见 Cargo.toml），避免 aws-lc-rs 的 cmake/NASM 构建成本。
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("TLS 配置失败: {e}"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server_name = rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|_| "WebDAV 主机名无效".to_string())?;
        let mut conn = rustls::ClientConnection::new(
            std::sync::Arc::new(config),
            server_name,
        )
        .map_err(|e| format!("TLS 初始化失败: {e}"))?;
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        tls.write_all(req.as_bytes())
            .and_then(|_| tls.write_all(body))
            .map_err(|e| format!("发送 WebDAV 请求失败: {e}"))?;
        tls.read_to_end(&mut raw_resp)
            .map_err(|e| format!("读取 WebDAV 响应失败: {e}"))?;
    } else {
        tcp.write_all(req.as_bytes())
            .and_then(|_| tcp.write_all(body))
            .map_err(|e| format!("发送 WebDAV 请求失败: {e}"))?;
        tcp.read_to_end(&mut raw_resp)
            .map_err(|e| format!("读取 WebDAV 响应失败: {e}"))?;
    }
    parse_http_response(&raw_resp)
}

fn parse_http_response(raw: &[u8]) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "WebDAV 响应格式错误".to_string())?;
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "WebDAV 响应状态行错误".to_string())?;
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let body = &raw[header_end + 4..];
    let chunked = headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked")
    });
    let decoded = if chunked {
        decode_chunked(body)
    } else {
        body.to_vec()
    };
    Ok((status, headers, decoded))
}

fn decode_chunked(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = data;
    loop {
        let Some(pos) = rest.windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_str = String::from_utf8_lossy(&rest[..pos]).to_string();
        let size = usize::from_str_radix(size_str.trim().split(';').next().unwrap_or(""), 16)
            .unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = pos + 2;
        let end = (start + size).min(rest.len());
        out.extend_from_slice(&rest[start..end]);
        if end + 2 > rest.len() {
            break;
        }
        rest = &rest[end + 2..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[test]
    fn md5_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"The quick brown fox jumps over the lazy dog"),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
    }

    #[test]
    fn digest_rfc7616_example() {
        // RFC 7616 §3.9.1 example (qop=auth).
        let challenge = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";
        let auth = digest_authorization(challenge, "GET", "/dir/index.html", "Mufasa", "Circle Of Life")
            .unwrap();
        // cnonce differs from RFC example, so recompute expected response.
        let ha1 = md5_hex(b"Mufasa:testrealm@host.com:Circle Of Life");
        let ha2 = md5_hex(b"GET:/dir/index.html");
        let expected = md5_hex(
            format!("{ha1}:dcd98b7102dd2f0e8b11d0f600bfb0c093:00000001:pinea-sync:auth:{ha2}")
                .as_bytes(),
        );
        assert!(auth.contains(&format!("response=\"{expected}\"")), "{auth}");
        assert!(auth.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\""));
    }

    #[test]
    fn propfind_parse() {
        let xml = r#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:">
        <D:response><D:href>/dav/pinea-sync/</D:href></D:response>
        <D:response><D:href>/dav/pinea-sync/meta.json</D:href></D:response>
        <D:response><D:href>https://dav.example.com/dav/pinea-sync/batch-dev1-3.enc</D:href></D:response>
        </D:multistatus>"#;
        let names = parse_propfind_names(xml, "pinea-sync");
        assert!(names.contains(&"meta.json".to_string()));
        assert!(names.contains(&"batch-dev1-3.enc".to_string()));
    }

    /// In-memory WebDAV mock: Basic auth, MKCOL/PUT/GET/DELETE/PROPFIND.
    fn mock_server() -> (String, Arc<Mutex<HashMap<String, Vec<u8>>>>) {
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let st = store.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let st = st.clone();
                std::thread::spawn(move || handle(&mut s, &st));
            }
        });
        (format!("http://{addr}/dav"), store)
    }

    fn handle(s: &mut std::net::TcpStream, store: &Arc<Mutex<HashMap<String, Vec<u8>>>>) {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 8192];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = s.read(&mut tmp).unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if header_end.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                    for line in head.lines() {
                        if let Some(v) = line.strip_prefix("content-length:") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
            if let Some(he) = header_end {
                if buf.len() >= he + content_len {
                    break;
                }
            }
        }
        let he = header_end.unwrap_or(buf.len());
        let head = String::from_utf8_lossy(&buf[..he]).to_string();
        let body = buf[he..].to_vec();
        let mut parts = head.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("/").to_string();
        let authed = head.to_lowercase().contains("authorization: basic ");
        let (status, resp_body): (u16, Vec<u8>) = if !authed {
            (401, Vec::new())
        } else {
            let mut map = store.lock().unwrap();
            match method.as_str() {
                "MKCOL" => (201, Vec::new()),
                "PUT" => {
                    map.insert(path.clone(), body);
                    (201, Vec::new())
                }
                "GET" => match map.get(&path) {
                    Some(v) => (200, v.clone()),
                    None => (404, Vec::new()),
                },
                "DELETE" => {
                    map.remove(&path);
                    (204, Vec::new())
                }
                "PROPFIND" => {
                    let mut xml = String::from(
                        "<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\">",
                    );
                    xml.push_str(&format!(
                        "<D:response><D:href>{path}</D:href></D:response>"
                    ));
                    for k in map.keys() {
                        if k.starts_with(&path) && k.len() > path.len() {
                            xml.push_str(&format!(
                                "<D:response><D:href>{k}</D:href></D:response>"
                            ));
                        }
                    }
                    xml.push_str("</D:multistatus>");
                    (207, xml.into_bytes())
                }
                _ => (405, Vec::new()),
            }
        };
        let resp = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            resp_body.len()
        );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.write_all(&resp_body);
    }

    fn status_server(
        status_for: impl Fn(&str, &str) -> u16 + Send + Sync + 'static,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut content_len = 0usize;
                let mut header_end = None;
                loop {
                    let n = s.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                            for line in head.lines() {
                                if let Some(v) = line.strip_prefix("content-length:") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                    if let Some(he) = header_end {
                        if buf.len() >= he + content_len {
                            break;
                        }
                    }
                }
                let he = header_end.unwrap_or(buf.len());
                let head = String::from_utf8_lossy(&buf[..he]).to_string();
                let mut parts = head.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("/");
                let status = status_for(method, path);
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        format!("http://{addr}/dav")
    }

    #[test]
    fn mkcol_405_verifies_existing_collection() {
        let missing = DavClient::new(DavConfig {
            base_url: status_server(|m, _| if m == "PROPFIND" { 404 } else { 405 }),
            username: "u".into(),
            password: "p".into(),
        });
        let err = missing.mkcol("pinea-sync").unwrap_err();
        assert!(err.contains("挂载点"), "{err}");

        let exists = DavClient::new(DavConfig {
            base_url: status_server(|m, _| if m == "PROPFIND" { 207 } else { 405 }),
            username: "u".into(),
            password: "p".into(),
        });
        exists.mkcol("pinea-sync").unwrap();
    }

    #[test]
    fn webdav_roundtrip_against_mock() {
        let (base, _store) = mock_server();
        let client = DavClient::new(DavConfig {
            base_url: base,
            username: "alice".into(),
            password: "app-pass".into(),
        });
        client.test_connection().unwrap();
        client.mkcol("pinea-sync").unwrap();
        client.put("pinea-sync/meta.json", b"{\"v\":1}").unwrap();
        client.put("pinea-sync/batch-a-1.enc", b"ciphertext").unwrap();
        let names = client.list("pinea-sync").unwrap();
        assert!(names.contains(&"meta.json".to_string()), "{names:?}");
        assert!(names.contains(&"batch-a-1.enc".to_string()), "{names:?}");
        assert_eq!(
            client.get("pinea-sync/meta.json").unwrap().unwrap(),
            b"{\"v\":1}"
        );
        assert!(client.get("pinea-sync/nope.enc").unwrap().is_none());
        client.delete("pinea-sync/batch-a-1.enc").unwrap();
        assert!(client.get("pinea-sync/batch-a-1.enc").unwrap().is_none());
    }
}
