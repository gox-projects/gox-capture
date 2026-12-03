//! 外部命令探测工具（ffmpeg 等）与进程名解析。
use std::path::PathBuf;
use std::process::Command;

pub fn which(name: &str) -> Option<PathBuf> {
    let out = Command::new("sh")
        .args(["-c", &format!("command -v {}", name)])
        .output()
        .ok()?;
    if !out.status.success() { return None; }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

pub fn ffmpeg_bin() -> Result<String, String> {
    which("ffmpeg")
        .map(|p| p.to_string_lossy().to_string())
        .ok_or_else(|| "未找到 ffmpeg，请把 ffmpeg 加入 PATH".into())
}

pub fn process_name(pid: u32) -> String {
    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = std::fs::read_to_string(format!("/proc/{pid}/comm")) {
            return s.trim().to_string();
        }
    }
    if let Ok(out) = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = s.lines().next() {
            return std::path::Path::new(line.trim())
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
        }
    }
    String::new()
}
