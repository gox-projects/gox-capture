//! Linux/X11 后端：x11rb 直连 X server，批量查询窗口（零外部进程）。
//! 相比 fork xdotool/xwininfo N 次，这是 Rust 版的核心性能优势。
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

use crate::model::{MonitorInfo, Rect, ScreenInfo, WindowInfo};
use crate::platform::detection::{process_name, which};
use crate::platform::WindowBackend;

pub struct X11Backend {
    display: String,
}

// 注：x11rb 的 request() 返回 Result<Cookie, ConnectionError>，
// cookie.reply() 返回 Result<Reply, ReplyError>（错误类型不同，不能 and_then 串联），
// 故各处统一写 .ok().and_then(|c| c.reply().ok())。
impl X11Backend {
    pub fn new() -> Result<Self, String> {
        let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
        // 不强制外部工具——x11rb 自己就能连 X server。
        let _ = (which("xdotool"), which("xwininfo"));
        {
            let (conn, _) = x11rb::connect(Some(&display))
                .map_err(|e| format!("连接 X server ({display}) 失败: {e}（是否需要 Xvfb？）"))?;
            drop(conn);
        }
        Ok(Self { display })
    }

    fn connect(&self) -> Result<(x11rb::rust_connection::RustConnection, usize), String> {
        let (conn, screen_num) = x11rb::connect(Some(&self.display))
            .map_err(|e| format!("连接 X server 失败: {e}"))?;
        Ok((conn, screen_num))
    }

    /// 读窗口名：优先 _NET_WM_NAME，回退 WM_NAME。
    fn window_title(conn: &impl Connection, win: Window) -> String {
        for atom_name in ["_NET_WM_NAME", "WM_NAME"] {
            let atom = match conn.intern_atom(false, atom_name.as_bytes()).ok()
                .and_then(|c| c.reply().ok()) {
                Some(r) => r.atom,
                None => continue,
            };
            if let Some(prop) = conn.get_property(false, win, atom, AtomEnum::ANY, 0, 1024)
                .ok().and_then(|c| c.reply().ok())
            {
                if prop.value_len > 0 && !prop.value.is_empty() {
                    if let Ok(s) = std::str::from_utf8(&prop.value) {
                        let t = s.trim_matches('\0').trim().to_string();
                        if !t.is_empty() { return t; }
                    }
                }
            }
        }
        String::new()
    }

    /// 读 _NET_WM_PID
    fn window_pid(conn: &impl Connection, win: Window) -> Option<u32> {
        let atom = conn.intern_atom(false, b"_NET_WM_PID").ok()
            .and_then(|c| c.reply().ok())?.atom;
        let prop = conn.get_property(false, win, atom, AtomEnum::CARDINAL, 0, 1)
            .ok().and_then(|c| c.reply().ok())?;
        if prop.value.len() >= 4 {
            Some(u32::from_ne_bytes([prop.value[0], prop.value[1], prop.value[2], prop.value[3]]))
        } else { None }
    }

    /// 绝对坐标：与 xwininfo "Absolute upper-left" 同口径，直接取 geometry 的 x/y。
    /// 不用 translate_coordinates——它含 border 偏移（xterm 会多出 1px，与权威口径差 1）。
    fn abs_geometry(conn: &impl Connection, win: Window)
        -> Option<(i32, i32, u32, u32)>
    {
        let geom = conn.get_geometry(win).ok().and_then(|c| c.reply().ok())?;
        Some((geom.x as i32, geom.y as i32, geom.width as u32, geom.height as u32))
    }
}

impl WindowBackend for X11Backend {
    fn name(&self) -> &'static str { "x11rb" }

    fn capabilities(&self) -> serde_json::Value {
        serde_json::json!({
            "backend": "x11rb",
            "available": true,
            "direct_x11": true,
            "xdotool": which("xdotool").is_some(),
            "ffmpeg": which("ffmpeg").is_some(),
        })
    }

    fn list_windows(&self, include_invisible: bool) -> Result<Vec<WindowInfo>, String> {
        let (conn, screen_num) = self.connect()?;
        let root = conn.setup().roots[screen_num].root;

        // 一次 query_tree 拿全部顶层窗口（无 fork 外部进程）
        let tree = conn.query_tree(root).ok().and_then(|c| c.reply().ok())
            .ok_or_else(|| "query_tree 失败".to_string())?;

        let mut windows = Vec::new();
        for &win in &tree.children {
            let attrs = match conn.get_window_attributes(win).ok().and_then(|c| c.reply().ok()) {
                Some(r) => r,
                None => continue,
            };
            let visible = attrs.map_state == MapState::VIEWABLE;
            if !visible && !include_invisible { continue; }
            if attrs.override_redirect && !include_invisible { continue; }

            let (x, y, w, h) = match Self::abs_geometry(&conn, win) {
                Some(v) => v,
                None => continue,
            };
            if w == 0 || h == 0 { continue; }

            let title = Self::window_title(&conn, win);
            let pid = Self::window_pid(&conn, win);
            let process = pid.map(process_name).unwrap_or_default();
            if title.is_empty() && process.is_empty() { continue; }

            let mut extra = std::collections::HashMap::new();
            extra.insert("xid".into(), serde_json::json!(win));
            extra.insert("map_state".into(), serde_json::json!(format!("{:?}", attrs.map_state)));

            windows.push(WindowInfo {
                id: win.to_string(),
                title,
                rect: Rect::new(x, y, w as i32, h as i32),
                pid,
                process_name: process,
                visible,
                extra,
            });
        }
        windows.sort_by(|a, b| {
            (a.pid.unwrap_or(0), &a.title).cmp(&(b.pid.unwrap_or(0), &b.title))
        });
        Ok(windows)
    }

    fn screen_info(&self) -> Result<ScreenInfo, String> {
        let (conn, screen_num) = self.connect()?;
        let screen = &conn.setup().roots[screen_num];
        let w = screen.width_in_pixels as u32;
        let h = screen.height_in_pixels as u32;
        Ok(ScreenInfo {
            width: w, height: h,
            bounds: Rect::new(0, 0, w as i32, h as i32),
            monitors: vec![MonitorInfo {
                rect: Rect::new(0, 0, w as i32, h as i32),
                name: "screen".into(), primary: true,
            }],
            scale_factor: 1.0,
        })
    }
}
