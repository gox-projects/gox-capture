//! 极简本地 HTTP 服务（纯 std，零 crate）：内嵌 DevTools 页面，提供文档 JSON 与截图。
use std::io::{Read, Write};
use std::net::TcpListener;

use crate::inspect::Loaded;

const PAGE: &str = include_str!("../web/inspector.html");

/// 把 JSON 内嵌到 <script> 时的安全处理：转义 < > & 防止 </script> 注入。
fn safe_json(s: &str) -> String {
    s.replace('<', "\\u003c").replace('>', "\\u003e").replace('&', "\\u0026")
}

/// 把页面中的占位符替换成真实数据（JSON 内嵌，转义 < 防脚本注入）。
/// live=true 时页面点元素会把选中命令转发给运行中的应用（后端画蒙层）。
fn render_page(doc_json: &str, view_json: &str, live: bool) -> String {
    PAGE.replace("/*__DOC__*/null", &safe_json(doc_json))
        .replace("/*__VIEW__*/null", view_json)
        .replace("/*__LIVE__*/false", if live { "true" } else { "false" })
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

/// 从 URL 的 query 串里取一个参数并百分号解码；找不到返回空串。
fn query_param(path: &str, name: &str) -> String {
    let q = match path.split_once('?') {
        Some((_, q)) => q,
        None => return String::new(),
    };
    let prefix = format!("{name}=");
    for pair in q.split('&') {
        if let Some(v) = pair.strip_prefix(&prefix) {
            return percent_decode(v);
        }
    }
    String::new()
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
        let page = render_page(&doc_json, &view_json, live);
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
                } else if let Some(on_s) = path.strip_prefix("/api/repaint?on=") {
                    let on = on_s.trim() == "1" || on_s.trim() == "true";
                    match api_agent.as_ref() {
                        Some(a) => match a.repaint(on) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true,\"on\":false}"),
                    }
                } else if path.starts_with("/api/props?") {
                    let node = query_param(path, "node");
                    match api_agent.as_ref() {
                        Some(a) => match a.props(&node) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true,\"props\":{}}"),
                    }
                } else if path.starts_with("/api/setprop?") {
                    let node = query_param(path, "node");
                    let key = query_param(path, "key");
                    let value = query_param(path, "value");
                    match api_agent.as_ref() {
                        Some(a) => match a.set_prop(&node, &key, &value) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true}"),
                    }
                } else if path.starts_with("/api/clearprop?") {
                    let node = query_param(path, "node");
                    let key = query_param(path, "key");
                    match api_agent.as_ref() {
                        Some(a) => match a.clear_prop(&node, &key) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true}"),
                    }
                } else if path == "/api/clearallprops" {
                    match api_agent.as_ref() {
                        Some(a) => match a.clear_all_props() {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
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
                } else if let Some(limit_s) = path.strip_prefix("/api/perf?limit=") {
                    let limit = limit_s.trim().parse::<u32>().unwrap_or(120);
                    match api_agent.as_ref() {
                        Some(a) => match a.perf(limit) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true,\"enabled\":false,\"frames\":[]}"),
                    }
                } else if path == "/api/perf" {
                    match api_agent.as_ref() {
                        Some(a) => match a.perf(120) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true,\"enabled\":false,\"frames\":[]}"),
                    }
                } else if let Some(limit_s) = path.strip_prefix("/api/mem?limit=") {
                    let limit = limit_s.trim().parse::<u32>().unwrap_or(120);
                    match api_agent.as_ref() {
                        Some(a) => match a.mem(limit) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true,\"enabled\":false,\"samples\":[]}"),
                    }
                } else if path == "/api/mem" {
                    match api_agent.as_ref() {
                        Some(a) => match a.mem(120) {
                            Ok(v) => {
                                let body = v.to_string();
                                http_response("200 OK", "application/json", body.as_bytes())
                            }
                            Err(e) => json_error(&e),
                        },
                        None => http_response("200 OK", "application/json", b"{\"ok\":true,\"enabled\":false,\"samples\":[]}"),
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
