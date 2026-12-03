//! 平台窗口探测后端。统一 trait，各平台实现。
use crate::model::{ScreenInfo, WindowInfo};

pub mod detection;

pub trait WindowBackend {
    fn name(&self) -> &'static str;
    fn list_windows(&self, include_invisible: bool) -> Result<Vec<WindowInfo>, String>;
    fn screen_info(&self) -> Result<ScreenInfo, String>;
    fn capabilities(&self) -> serde_json::Value;
}

#[cfg(target_os = "linux")]
pub mod x11;
#[cfg(target_os = "linux")]
pub fn detect() -> Result<Box<dyn WindowBackend>, String> {
    Ok(Box::new(x11::X11Backend::new()?))
}

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
pub fn detect() -> Result<Box<dyn WindowBackend>, String> {
    Ok(Box::new(windows::WindowsBackend))
}

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub fn detect() -> Result<Box<dyn WindowBackend>, String> {
    Ok(Box::new(macos::MacOSBackend))
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub fn detect() -> Result<Box<dyn WindowBackend>, String> {
    Err(format!("不支持的操作系统: {}", std::env::consts::OS))
}

/// 按 名称/PID/ID 定位唯一窗口；多匹配取面积最大者。
pub fn resolve_window(
    backend: &dyn WindowBackend,
    name: &str,
    pid: Option<u32>,
    wid: &str,
) -> Result<WindowInfo, String> {
    let windows = backend.list_windows(false)?;
    let mut matched: Vec<WindowInfo> = windows
        .into_iter()
        .filter(|w| w.matches(name, pid, wid))
        .collect();
    if matched.is_empty() {
        let mut parts = Vec::new();
        if !name.is_empty() { parts.push(format!("name~{name}")); }
        if let Some(p) = pid { parts.push(format!("pid={p}")); }
        if !wid.is_empty() { parts.push(format!("id={wid}")); }
        return Err(format!("未找到匹配窗口: {}（当前可见窗口 {} 个）", parts.join(", "), backend.list_windows(false)?.len()));
    }
    matched.sort_by(|a, b| b.rect.area().cmp(&a.rect.area()));
    Ok(matched.remove(0))
}
