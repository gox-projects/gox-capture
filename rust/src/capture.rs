//! 截图与录制：ffmpeg x11grab(Linux) / gdigrab(Win) / avfoundation(Mac)。
//! 目标矩形解析统一：全屏 / 窗口 / 绝对坐标 / 窗口内相对坐标。
use std::path::Path;
use std::process::Command;

use crate::model::{Rect, WindowInfo};
use crate::platform::detection::ffmpeg_bin;
use crate::platform::{resolve_window, WindowBackend};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source { Window, WindowRelative, Rect, Fullscreen }

impl Source {
    pub fn as_str(&self) -> &'static str {
        match self {
            Source::Window => "window",
            Source::WindowRelative => "window-relative",
            Source::Rect => "rect",
            Source::Fullscreen => "fullscreen",
        }
    }
}

#[allow(dead_code)] // window 字段保留目标窗口上下文，供后续扩展
#[derive(Debug, Clone)]
pub struct Target {
    pub rect: Rect,
    pub source: Source,
    pub window: Option<WindowInfo>,
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_target(
    backend: &dyn WindowBackend,
    name: &str, pid: Option<u32>, wid: &str,
    rect: Option<Rect>, rel: Option<Rect>,
) -> Result<Target, String> {
    if !name.is_empty() || pid.is_some() || !wid.is_empty() {
        let w = resolve_window(backend, name, pid, wid)?;
        if let Some(r) = rel {
            return Ok(Target { rect: r.offset(w.rect.x, w.rect.y), source: Source::WindowRelative, window: Some(w) });
        }
        if let Some(r) = rect {
            return Ok(Target { rect: r, source: Source::Rect, window: Some(w) });
        }
        return Ok(Target { rect: w.rect, source: Source::Window, window: Some(w) });
    }
    if rel.is_some() {
        return Err("--rel 需要配合 --window / --pid / --id 指定基准窗口".into());
    }
    if let Some(r) = rect {
        return Ok(Target { rect: r, source: Source::Rect, window: None });
    }
    let s = backend.screen_info()?;
    Ok(Target { rect: s.bounds, source: Source::Fullscreen, window: None })
}

fn ensure_parent(path: &str) -> Result<(), String> {
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
        }
    }
    Ok(())
}

/// 抓屏：ffmpeg x11grab 单帧 → PNG，写到 out_path。
pub fn screenshot(target: &Target, out_path: &str) -> Result<(u32, u32, u64), String> {
    if !target.rect.valid() { return Err(format!("无效截图区域: {}", target.rect)); }
    ensure_parent(out_path)?;
    let ff = ffmpeg_bin()?;
    let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
    let r = target.rect;

    #[cfg(target_os = "linux")]
    let input: Vec<String> = vec![
        "-f".into(), "x11grab".into(),
        "-video_size".into(), format!("{}x{}", r.w, r.h),
        "-draw_mouse".into(), "0".into(),
        "-i".into(), format!("{}+{},{}", display, r.x, r.y),
    ];
    #[cfg(target_os = "windows")]
    let input: Vec<String> = vec![
        "-f".into(), "gdigrab".into(),
        "-offset_x".into(), r.x.to_string(), "-offset_y".into(), r.y.to_string(),
        "-video_size".into(), format!("{}x{}", r.w, r.h),
        "-draw_mouse".into(), "0".into(),
        "-i".into(), "desktop".into(),
    ];
    #[cfg(target_os = "macos")]
    let input: Vec<String> = vec![
        "-f".into(), "avfoundation".into(), "-i".into(), "0:none".into(),
        "-vf".into(), format!("crop={}:{}:{}:{}", r.w, r.h, r.x, r.y),
    ];
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let input: Vec<String> = return Err("不支持的平台".into());

    let mut cmd = Command::new(&ff);
    cmd.arg("-y").arg("-hide_banner").arg("-loglevel").arg("error");
    for a in &input { cmd.arg(a); }
    cmd.arg("-frames:v").arg("1")
       .arg("-f").arg("image2")
       .arg(out_path);

    let out = cmd.output().map_err(|e| format!("ffmpeg 执行失败: {e}"))?;
    if !out.status.success() {
        return Err(format!("ffmpeg 截图失败: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let bytes = std::fs::metadata(out_path).map_err(|e| e.to_string())?.len();
    Ok((r.w, r.h, bytes))
}

/// 录制输入参数
#[cfg(target_os = "linux")]
fn record_input(r: &Rect, fps: u32, show_mouse: bool) -> Vec<String> {
    let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
    vec![
        "-f".into(), "x11grab".into(), "-framerate".into(), fps.to_string(),
        "-video_size".into(), format!("{}x{}", r.w, r.h),
        "-draw_mouse".into(), if show_mouse { "1" } else { "0" }.into(),
        "-i".into(), format!("{}+{},{}", display, r.x, r.y),
    ]
}
#[cfg(target_os = "windows")]
fn record_input(r: &Rect, fps: u32, show_mouse: bool) -> Vec<String> {
    vec![
        "-f".into(), "gdigrab".into(), "-framerate".into(), fps.to_string(),
        "-offset_x".into(), r.x.to_string(), "-offset_y".into(), r.y.to_string(),
        "-video_size".into(), format!("{}x{}", r.w, r.h),
        "-draw_mouse".into(), if show_mouse { "1" } else { "0" }.into(),
        "-i".into(), "desktop".into(),
    ]
}
#[cfg(target_os = "macos")]
fn record_input(r: &Rect, fps: u32, _show_mouse: bool) -> Vec<String> {
    vec![
        "-f".into(), "avfoundation".into(), "-framerate".into(), fps.to_string(),
        "-i".into(), "0:none".into(),
        "-vf".into(), format!("crop={}:{}:{}:{}", r.w, r.h, r.x, r.y),
    ]
}

fn h264_args() -> Vec<String> {
    // 优先 libx264，退回 libopenh264，再退回 mpeg4
    if let Ok(ff) = ffmpeg_bin() {
        if let Ok(out) = Command::new(&ff).arg("-hide_banner").arg("-encoders").output() {
            let s = String::from_utf8_lossy(&out.stdout);
            if s.contains("libx264") {
                return vec!["-c:v".into(), "libx264".into(), "-preset".into(), "veryfast".into(),
                            "-crf".into(), "20".into(), "-pix_fmt".into(), "yuv420p".into()];
            }
            if s.contains("libopenh264") {
                return vec!["-c:v".into(), "libopenh264".into(), "-b:v".into(), "4M".into(),
                            "-pix_fmt".into(), "yuv420p".into()];
            }
        }
    }
    vec!["-c:v".into(), "mpeg4".into(), "-q:v".into(), "3".into(), "-pix_fmt".into(), "yuv420p".into()]
}

pub struct RecordResult {
    pub path: String,
    pub rect: Rect,
    pub fps: u32,
    pub duration: f64,
    pub bytes: u64,
    pub codec: String,
    pub source: Source,
}

impl RecordResult {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "rect": self.rect,
            "fps": self.fps,
            "duration": self.duration,
            "bytes": self.bytes,
            "codec": self.codec,
            "source": self.source.as_str(),
        })
    }
}

pub fn record_video(target: &Target, out_path: &str, duration: f64, fps: u32,
                    show_mouse: bool) -> Result<RecordResult, String> {
    if !target.rect.valid() { return Err(format!("无效录制区域: {}", target.rect)); }
    ensure_parent(out_path)?;
    let ff = ffmpeg_bin()?;
    let r = target.rect;
    let mut cmd = Command::new(&ff);
    cmd.arg("-y").arg("-hide_banner").arg("-loglevel").arg("error");
    for a in &record_input(&r, fps, show_mouse) { cmd.arg(a); }
    cmd.arg("-t").arg(format!("{duration:.3}"));
    for a in &h264_args() { cmd.arg(a); }
    cmd.arg("-movflags").arg("+faststart").arg(out_path);

    let out = cmd.output().map_err(|e| format!("ffmpeg 执行失败: {e}"))?;
    if !out.status.success() {
        return Err(format!("录制失败: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let bytes = std::fs::metadata(out_path).map_err(|e| e.to_string())?.len();
    Ok(RecordResult {
        path: std::fs::canonicalize(out_path).map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| out_path.into()),
        rect: r, fps, duration, bytes,
        codec: Path::new(out_path).extension().map(|e| e.to_string_lossy().to_string())
                 .unwrap_or_else(|| "mp4".into()),
        source: target.source,
    })
}

pub fn record_gif(target: &Target, out_path: &str, duration: f64, fps: u32,
                  width: u32, show_mouse: bool) -> Result<RecordResult, String> {
    if !target.rect.valid() { return Err(format!("无效录制区域: {}", target.rect)); }
    ensure_parent(out_path)?;
    let ff = ffmpeg_bin()?;
    let mut tmp = std::env::temp_dir();
    tmp.push(format!("gxcap-{}.mp4", std::process::id()));
    let tmp_path = tmp.to_string_lossy().to_string();
    let tmp_palette = format!("{tmp_path}.palette.png");

    let result = (|| -> Result<RecordResult, String> {
        record_video(target, &tmp_path, duration, fps, show_mouse)?;
        let scale = if width > 0 { format!("scale={width}:-1:flags=lanczos,") } else { String::new() };
        // 段1：调色板
        let out1 = Command::new(&ff).arg("-y").arg("-hide_banner").arg("-loglevel").arg("error")
            .arg("-i").arg(&tmp_path)
            .arg("-vf").arg(format!("{scale}fps={fps},palettegen=stats_mode=diff"))
            .arg(&tmp_palette).output().map_err(|e| e.to_string())?;
        if !out1.status.success() {
            return Err(format!("GIF 调色板失败: {}", String::from_utf8_lossy(&out1.stderr)));
        }
        // 段2：paletteuse
        let filter = format!("{scale}fps={fps}[x];[x][1:v]paletteuse=dither=bayer:bayer_scale=3");
        let out2 = Command::new(&ff).arg("-y").arg("-hide_banner").arg("-loglevel").arg("error")
            .arg("-i").arg(&tmp_path).arg("-i").arg(&tmp_palette)
            .arg("-lavfi").arg(filter)
            .arg("-loop").arg("0").arg(out_path).output().map_err(|e| e.to_string())?;
        if !out2.status.success() {
            return Err(format!("GIF 编码失败: {}", String::from_utf8_lossy(&out2.stderr)));
        }
        let bytes = std::fs::metadata(out_path).map_err(|e| e.to_string())?.len();
        Ok(RecordResult {
            path: std::fs::canonicalize(out_path).map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|_| out_path.into()),
            rect: target.rect, fps, duration, bytes,
            codec: "gif".into(), source: target.source,
        })
    })();

    let _ = std::fs::remove_file(&tmp_path);
    let _ = std::fs::remove_file(&tmp_palette);
    result
}
