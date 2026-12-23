//! Embedded shell assets served over wry's `pinea` custom protocol.
//!
//! Only the four static UI files are served (path whitelist); unknown paths
//! return 404. The HTML document carries a CSP with no remote origins:/n//! shell IPC travels over `window.ipc.postMessage` in the same document.

use std::borrow::Cow;
use wry::http::{header, Request, Response, StatusCode};

const INDEX_HTML: &str = include_str!("../../ui/index.html");
const APP_JS: &str = include_str!("../../ui/app.js");
const APP_CSS: &str = include_str!("../../ui/app.css");
const SHORTCUTS_JS: &str = include_str!("../../ui/shortcuts.js");

/// Shell API calls travel over `window.__PINEA__` -> `window.ipc.postMessage`
/// (same document), so only `'self'` is needed for connect-src.
pub const CSP: &str = "default-src 'self'; img-src 'self' data: https: http:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; connect-src 'self'";

pub fn handle(_webview_id: &str, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path();
    let (body, mime, html, status) = match path {
        "/" | "/index.html" => (INDEX_HTML, "text/html; charset=utf-8", true, StatusCode::OK),
        "/app.js" => (APP_JS, "text/javascript; charset=utf-8", false, StatusCode::OK),
        "/app.css" => (APP_CSS, "text/css; charset=utf-8", false, StatusCode::OK),
        "/shortcuts.js" => (SHORTCUTS_JS, "text/javascript; charset=utf-8", false, StatusCode::OK),
        _ => ("Not Found", "text/plain; charset=utf-8", false, StatusCode::NOT_FOUND),
    };

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store");
    if html {
        builder = builder.header(header::CONTENT_SECURITY_POLICY, CSP);
    }
    builder
        .body(Cow::Borrowed(body.as_bytes()))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])))
}
