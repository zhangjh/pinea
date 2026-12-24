//! Embedded shell assets served over wry's `pinea` custom protocol.
//!
//! Only the whitelisted static UI files are served; unknown paths return 404.
//! The HTML document carries a CSP with no remote origins: shell IPC travels
//! over `window.ipc.postMessage` in the same document.

use std::borrow::Cow;
use wry::http::{header, Request, Response, StatusCode};

const INDEX_HTML: &[u8] = include_bytes!("../../ui/index.html");
const APP_JS: &[u8] = include_bytes!("../../ui/app.js");
const APP_CSS: &[u8] = include_bytes!("../../ui/app.css");
const SHORTCUTS_JS: &[u8] = include_bytes!("../../ui/shortcuts.js");
/// 关于卡片的微信公众号 / 赞赏码图片（原图缩放到 280px 后随二进制内嵌）。
const ABOUT_WECHAT_PNG: &[u8] = include_bytes!("../../ui/assets/about-wechat.png");
const ABOUT_SPONSOR_PNG: &[u8] = include_bytes!("../../ui/assets/about-sponsor.png");

/// Shell API calls travel over `window.__PINEA__` -> `window.ipc.postMessage`
/// (same document), so only `'self'` is needed for connect-src.
pub const CSP: &str = "default-src 'self'; img-src 'self' data: https: http:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; connect-src 'self'";

pub fn handle(_webview_id: &str, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path();
    let (body, mime, html, status) = match path {
        "/" | "/index.html" => (
            INDEX_HTML,
            "text/html; charset=utf-8",
            true,
            StatusCode::OK,
        ),
        "/app.js" => (
            APP_JS,
            "text/javascript; charset=utf-8",
            false,
            StatusCode::OK,
        ),
        "/app.css" => (APP_CSS, "text/css; charset=utf-8", false, StatusCode::OK),
        "/shortcuts.js" => (
            SHORTCUTS_JS,
            "text/javascript; charset=utf-8",
            false,
            StatusCode::OK,
        ),
        "/assets/about-wechat.png" => (ABOUT_WECHAT_PNG, "image/png", false, StatusCode::OK),
        "/assets/about-sponsor.png" => (ABOUT_SPONSOR_PNG, "image/png", false, StatusCode::OK),
        _ => (
            b"Not Found" as &[u8],
            "text/plain; charset=utf-8",
            false,
            StatusCode::NOT_FOUND,
        ),
    };

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store");
    if html {
        builder = builder.header(header::CONTENT_SECURITY_POLICY, CSP);
    }
    builder
        .body(Cow::Borrowed(body))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])))
}
