//! 极简本地 HTTP 服务（纯 std，零 crate）：内嵌 DevTools 页面，提供文档 JSON 与截图。
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use crate::inspect::Loaded;

const PAGE: &str = include_str!("../web/inspector.html");

/// 把 JSON 内嵌到 <script> 时的安全处理：转义 < > & 防止 </script> 注入。
fn safe_json(s: &str) -> String {
    s.replace('<', "\\u003c").replace('>', "\\u003e").replace('&', "\\u0026")
}

/// 把页面中的占位符替换成真实数据（JSON 内嵌，转义 < 防脚本注入）。
fn render_page(doc_json: &str, img_data: Option<&str>, view_json: &str) -> String {
    let img = img_data.map(|s| format!("\"{s}\"")).unwrap_or_else(|| "null".into());
    PAGE.replace("/*__DOC__*/null", &safe_json(doc_json))
        .replace("/*__IMG__*/null", &img)
        .replace("/*__VIEW__*/null", view_json)
}

fn content_type(path: &str) -> &'static str {
    if path.ends_with(".png") { "image/png" }
    else if path.ends_with(".jpg") || path.ends_with(".jpeg") { "image/jpeg" }
    else if path.ends_with(".gif") { "image/gif" }
    else { "application/octet-stream" }
}

fn resolve_image(doc: &Loaded) -> Option<String> {
    if doc.doc.png.is_empty() { return None; }
    let p = if Path::new(&doc.doc.png).is_absolute() {
        PathBuf::from(&doc.doc.png)
    } else {
        doc.base_dir.join(&doc.doc.png)
    };
    if !p.exists() { return None; }
    // 用 data URL 内嵌页面，避免图片路径暴露与额外请求
    let bytes = std::fs::read(&p).ok()?;
    let enc = base64_simple(&bytes);
    let mime = content_type(&p.to_string_lossy());
    let data = format!("data:{mime};base64,{enc}");
    Some(data)
}

/// 极简 base64（无 crate），用于内嵌截图。
fn base64_simple(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    let mut i = 0;
    while i < data.len() {
        let a = data[i] as u32;
        let b = if i + 1 < data.len() { data[i+1] as u32 } else { 0 };
        let c = if i + 2 < data.len() { data[i+2] as u32 } else { 0 };
        let n = (a << 16) | (b << 8) | c;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if i + 1 < data.len() { T[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if i + 2 < data.len() { T[(n & 63) as usize] as char } else { '=' });
        i += 3;
    }
    out
}

fn http_response(status: &str, ctype: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut out = head.into_bytes();
    out.extend_from_slice(body);
    out
}

pub struct Server {
    pub addr: String,
}

impl Server {
    pub fn start(doc: Loaded, bind: &str) -> Result<Self, String> {
        let listener = TcpListener::bind(bind)
            .map_err(|e| format!("绑定 {bind} 失败: {e}（端口被占用？可用 --port 换一个）"))?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?.to_string();

        let doc_json = serde_json::to_string(&doc.doc).map_err(|e| e.to_string())?;
        let view_json = serde_json::to_string(&doc.doc.viewport).map_err(|e| e.to_string())?;
        let img_data = resolve_image(&doc);
        let page = render_page(&doc_json, img_data.as_deref(), &view_json);
        let page_bytes = page.into_bytes();

        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream { Ok(s) => s, Err(_) => continue };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                let resp = if path == "/" || path == "/index.html" || path == "" {
                    http_response("200 OK", "text/html", &page_bytes)
                } else if path == "/health" {
                    http_response("200 OK", "application/json", b"{\"ok\":true}")
                } else if path == "/favicon.ico" {
                    http_response("204 No Content", "image/x-icon", b"")
                } else {
                    http_response("404 Not Found", "text/plain", b"not found")
                };
                let _ = stream.write_all(&resp);
                let _ = stream.flush();
            }
        });
        Ok(Server { addr })
    }

    pub fn url(&self) -> String {
        // 0.0.0.0 绑定时给本机用 127.0.0.1
        let host = if self.addr.starts_with("0.0.0.0") {
            self.addr.replacen("0.0.0.0", "127.0.0.1", 1)
        } else { self.addr.clone() };
        format!("http://{host}/")
    }
}
