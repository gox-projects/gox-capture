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
/// live=true 时页面点元素会把选中命令转发给运行中的应用（后端画蒙层）。
fn render_page(doc_json: &str, img_data: Option<&str>, view_json: &str, live: bool) -> String {
    let img = img_data.map(|s| format!("\"{s}\"")).unwrap_or_else(|| "null".into());
    PAGE.replace("/*__DOC__*/null", &safe_json(doc_json))
        .replace("/*__IMG__*/null", &img)
        .replace("/*__VIEW__*/null", view_json)
        .replace("/*__LIVE__*/false", if live { "true" } else { "false" })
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

/// 极简 URL 百分号解码（node id 一般是数字/短串，够用）。
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h = |c: u8| -> Option<u8> {
                match c { b'0'..=b'9' => Some(c-b'0'), b'a'..=b'f' => Some(c-b'a'+10), b'A'..=b'F' => Some(c-b'A'+10), _ => None }
            };
            if let (Some(a), Some(b)) = (h(bytes[i+1]), h(bytes[i+2])) {
                out.push(a * 16 + b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn json_error(msg: &str) -> Vec<u8> {
    let body = serde_json::json!({"ok":false,"error":msg}).to_string();
    http_response("200 OK", "application/json", body.as_bytes())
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
    /// live 模式的 agent 连接（持有它=持有到应用的长连接，drop 时连接断开→后端清蒙层）。
    /// Arc 让 HTTP 线程与 Server 共享；Server drop 后线程内仍可能存活，但进程退出即断。
    #[allow(dead_code)]
    agent: Option<std::sync::Arc<crate::bridge::Agent>>,
}

impl Server {
    /// 普通模式：只展示快照，不与运行中的应用联动。
    pub fn start(doc: Loaded, bind: &str) -> Result<Self, String> {
        Self::start_inner(doc, bind, None)
    }

    /// live 模式：额外持有到应用的连接，页面点选经 API 转发给应用画蒙层。
    pub fn start_live(doc: Loaded, bind: &str, agent: crate::bridge::Agent) -> Result<Self, String> {
        Self::start_inner(doc, bind, Some(std::sync::Arc::new(agent)))
    }

    fn start_inner(doc: Loaded, bind: &str, agent: Option<std::sync::Arc<crate::bridge::Agent>>) -> Result<Self, String> {
        let listener = TcpListener::bind(bind)
            .map_err(|e| format!("绑定 {bind} 失败: {e}（端口被占用？可用 --port 换一个）"))?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?.to_string();
        let live = agent.is_some();

        let doc_json = serde_json::to_string(&doc.doc).map_err(|e| e.to_string())?;
        let view_json = serde_json::to_string(&doc.doc.viewport).map_err(|e| e.to_string())?;
        let img_data = resolve_image(&doc);
        let page = render_page(&doc_json, img_data.as_deref(), &view_json, live);
        let page_bytes = page.into_bytes();

        // API 处理器持有的 agent 克隆（与 Server 共享同一连接）。
        let api_agent = agent.clone();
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
                } else if let Some(node) = path.strip_prefix("/api/select?node=") {
                    let node = percent_decode(node);
                    match api_agent.as_ref() {
                        Some(a) => match a.select(&node) {
                            Ok(true) => http_response("200 OK", "application/json", b"{\"ok\":true}"),
                            Ok(false) => http_response("200 OK", "application/json", b"{\"ok\":false,\"error\":\"node not found\"}"),
                            Err(e) => json_error(&e),
                        },
                        None => json_error("非 live 模式，无法转发选中"),
                    }
                } else if path == "/api/clear" {
                    match api_agent.as_ref() {
                        Some(a) => match a.clear() {
                            Ok(_) => http_response("200 OK", "application/json", b"{\"ok\":true}"),
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true}"),
                    }
                } else if let Some(since_s) = path.strip_prefix("/api/logs?since=") {
                    let since = since_s.trim().parse::<u64>().unwrap_or(0);
                    match api_agent.as_ref() {
                        Some(a) => match a.logs(since) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true,\"logs\":[]}"),
                    }
                } else {
                    http_response("404 Not Found", "text/plain", b"not found")
                };
                let _ = stream.write_all(&resp);
                let _ = stream.flush();
            }
        });
        Ok(Server { addr, agent })
    }

    pub fn url(&self) -> String {
        // 0.0.0.0 绑定时给本机用 127.0.0.1
        let host = if self.addr.starts_with("0.0.0.0") {
            self.addr.replacen("0.0.0.0", "127.0.0.1", 1)
        } else { self.addr.clone() };
        format!("http://{host}/")
    }
}
