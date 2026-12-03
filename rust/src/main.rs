//! gxcap — 跨平台桌面窗口探测 / 截图 / 录屏 / GIF 工具（Rust 版）。
//!
//! 子命令：windows / locate / shot / record / gif / info
//! 与 Python 版命令接口、JSON 输出、坐标语义完全兼容。
mod model;
mod platform;
mod capture;
mod detection {
    pub use crate::platform::detection::*;
}

use platform::{detect, resolve_window, WindowBackend};

const VERSION: &str = "0.2.0";

#[derive(Default, Debug)]
struct Args {
    cmd: String,
    json: bool,
    include_invisible: bool,
    name: String,        // --name (windows 过滤)
    window: String,
    pid: Option<u32>,
    wid: String,
    rect: String,
    rel: String,
    output: String,
    format: String,
    duration: f64,
    fps: u32,
    width: u32,
    no_mouse: bool,
}

fn usage() -> &'static str {
    "gxcap — 跨平台桌面窗口探测 / 截图 / 录屏 / GIF 工具\n\n\
命令:\n\
  windows   列出桌面窗口（位置/尺寸/标题/PID/进程名）\n\
  locate    定位一个窗口，输出位置信息\n\
  shot      截图（全屏/窗口/坐标区域）\n\
  record    录制视频（mp4）\n\
  gif       录制 GIF\n\
  info      环境与能力探测\n\n\
坐标与窗口选择:\n\
  --window NAME   按标题/进程名子串选窗口\n\
  --pid N         按 PID 选窗口\n\
  --id ID         按窗口 ID 选窗口\n\
  --rect X,Y,W,H  屏幕绝对坐标区域\n\
  --rel X,Y,W,H   相对所选窗口左上角的区域\n\n\
示例:\n\
  gxcap windows --json\n\
  gxcap locate --window desktop-demo\n\
  gxcap shot --window Chrome -o shot.png\n\
  gxcap shot --rect 100,100,800,600 -o area.png\n\
  gxcap record --rect 0,0,1280,720 --duration 8 -o demo.mp4\n\
  gxcap gif --window Notepad --duration 3 --width 640 -o demo.gif"
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    if argv.is_empty() { return Err("缺少命令".into()); }
    let mut a = Args {
        format: "png".into(),
        duration: 5.0,
        fps: 30,
        ..Default::default()
    };
    a.cmd = argv[0].clone();
    if a.cmd == "help" || a.cmd == "-h" || a.cmd == "--help" {
        println!("{}", usage());
        std::process::exit(0);
    }
    if !["windows", "locate", "shot", "record", "gif", "info"].contains(&a.cmd.as_str()) {
        return Err(format!("未知命令 {:?}", a.cmd));
    }
    if a.cmd == "gif" { a.duration = 3.0; a.fps = 15; }

    let mut i = 1;
    while i < argv.len() {
        let key = argv[i].clone();
        match key.as_str() {
            "--json" => a.json = true,
            "--include-invisible" => a.include_invisible = true,
            "--no-mouse" => a.no_mouse = true,
            "--name" => a.name = take_value(argv, &mut i, &key)?,
            "--window" => a.window = take_value(argv, &mut i, &key)?,
            "--pid" => a.pid = Some(take_value(argv, &mut i, &key)?
                .parse().map_err(|_| "--pid 必须是整数")?),
            "--id" => a.wid = take_value(argv, &mut i, &key)?,
            "--rect" => a.rect = take_value(argv, &mut i, &key)?,
            "--rel" => a.rel = take_value(argv, &mut i, &key)?,
            "-o" | "--output" => a.output = take_value(argv, &mut i, &key)?,
            "--format" => a.format = take_value(argv, &mut i, &key)?,
            "--duration" => a.duration = take_value(argv, &mut i, &key)?
                .parse().map_err(|_| "--duration 必须是数字")?,
            "--fps" => a.fps = take_value(argv, &mut i, &key)?
                .parse().map_err(|_| "--fps 必须是整数")?,
            "--width" => a.width = take_value(argv, &mut i, &key)?
                .parse().map_err(|_| "--width 必须是整数")?,
            "--version" => { println!("gxcap {VERSION}"); std::process::exit(0); }
            _ => return Err(format!("未知参数 {key}")),
        }
        i += 1;
    }
    Ok(a)
}

fn take_value(argv: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    if *i >= argv.len() { return Err(format!("{flag} 缺少参数")); }
    Ok(argv[*i].clone())
}

fn emit(value: serde_json::Value, json: bool, text: &str) {
    if json {
        println!("{}", serde_json::to_string_pretty(&value).unwrap_or_else(|e| e.to_string()));
    } else {
        println!("{text}");
    }
}

fn default_output(ext: &str) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    format!("gxcap-{ts}.{ext}")
}

fn human_size(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if v < 1024.0 { return format!("{v:.0}{unit}"); }
        v /= 1024.0;
    }
    format!("{v:.1}TB")
}

fn cmd_windows(a: &Args, b: &dyn WindowBackend) -> Result<(), String> {
    let mut wins = b.list_windows(a.include_invisible)?;
    if !a.name.is_empty() {
        wins.retain(|w| w.matches(&a.name, None, ""));
    }
    if a.json {
        emit(serde_json::to_value(&wins).unwrap(), true, "");
    } else {
        let mut lines = vec![format!("{:<12} {:<8} {:<20} {:<22} 标题", "ID", "PID", "进程", "位置/尺寸")];
        for w in &wins {
            lines.push(format!("{:<12} {:<8} {:<20} {:<22} {}",
                &w.id[..w.id.len().min(12)],
                w.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                &w.process_name[..w.process_name.len().min(20)],
                w.rect.to_string(), w.title));
        }
        emit(serde_json::Value::Null, false, &lines.join("\n"));
    }
    Ok(())
}

fn cmd_locate(a: &Args, b: &dyn WindowBackend) -> Result<(), String> {
    let w = resolve_window(b, &a.window, a.pid, &a.wid)?;
    let text = format!(
        "窗口 ID : {}\n标题    : {}\n进程    : {} (PID {})\n位置    : ({}, {})\n尺寸    : {} x {}\n矩形    : {}\n可见    : {}",
        w.id, w.title, w.process_name,
        w.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
        w.rect.x, w.rect.y, w.rect.w, w.rect.h, w.rect, w.visible,
    );
    emit(serde_json::to_value(&w).unwrap(), a.json, &text);
    Ok(())
}

fn target_of(a: &Args, b: &dyn WindowBackend) -> Result<capture::Target, String> {
    use model::parse_rect;
    let rect = if a.rect.is_empty() { None } else { Some(parse_rect(&a.rect)?) };
    let rel = if a.rel.is_empty() { None } else { Some(parse_rect(&a.rel)?) };
    capture::resolve_target(b, &a.window, a.pid, &a.wid, rect, rel)
}

fn cmd_shot(a: &Args, b: &dyn WindowBackend) -> Result<(), String> {
    let t = target_of(a, b)?;
    let mut out = if a.output.is_empty() { default_output(&a.format) } else { a.output.clone() };
    if a.format == "jpg" && !out.ends_with(".jpg") && !out.ends_with(".jpeg") { out.push_str(".jpg"); }
    let (w, h, bytes) = capture::screenshot(&t, &out)?;
    let path = std::fs::canonicalize(&out).map(|p| p.to_string_lossy().to_string()).unwrap_or(out.clone());
    let v = serde_json::json!({
        "path": path,
        "rect": t.rect, "width": w, "height": h, "bytes": bytes, "source": t.source.as_str(),
    });
    let text = format!("已截图: {out}\n区域: {}  尺寸: {w}x{h}  大小: {}  来源: {}",
        t.rect, human_size(bytes), t.source.as_str());
    emit(v, a.json, &text);
    Ok(())
}

fn cmd_record(a: &Args, b: &dyn WindowBackend) -> Result<(), String> {
    let t = target_of(a, b)?;
    let out = if a.output.is_empty() { default_output("mp4") } else { a.output.clone() };
    let r = capture::record_video(&t, &out, a.duration, a.fps, !a.no_mouse)?;
    let text = format!("已录制: {out}\n区域: {}  时长: {}s  {}fps  大小: {}",
        r.rect, r.duration, r.fps, human_size(r.bytes));
    emit(r.to_json(), a.json, &text);
    Ok(())
}

fn cmd_gif(a: &Args, b: &dyn WindowBackend) -> Result<(), String> {
    let t = target_of(a, b)?;
    let out = if a.output.is_empty() { default_output("gif") } else { a.output.clone() };
    let r = capture::record_gif(&t, &out, a.duration, a.fps, a.width, !a.no_mouse)?;
    let text = format!("已录制 GIF: {out}\n区域: {}  时长: {}s  {}fps  大小: {}",
        r.rect, r.duration, r.fps, human_size(r.bytes));
    emit(r.to_json(), a.json, &text);
    Ok(())
}

fn cmd_info(a: &Args, b: &dyn WindowBackend) -> Result<(), String> {
    let mut v = serde_json::json!({
        "version": VERSION,
        "platform": std::env::consts::OS,
        "backend": b.capabilities(),
        "implementation": "rust",
        "tools": {
            "ffmpeg": detection::ffmpeg_bin().ok(),
            "ffprobe": detection::which("ffprobe").map(|p| p.to_string_lossy().to_string()),
            "scrot": detection::which("scrot").map(|p| p.to_string_lossy().to_string()),
        },
    });
    if let Ok(s) = b.screen_info() {
        v["screen"] = serde_json::to_value(&s).unwrap();
    }
    let text = format!("gxcap {VERSION} (rust)  platform={}  backend={}",
        std::env::consts::OS, b.name());
    emit(v, a.json, &text);
    Ok(())
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            if argv.iter().any(|x| x == "--json") {
                println!("{}", serde_json::json!({"error": e}));
            } else {
                eprintln!("error: {e}");
            }
            std::process::exit(2);
        }
    };
    let result = (|| -> Result<(), String> {
        let backend = detect()?;
        match args.cmd.as_str() {
            "windows" => cmd_windows(&args, backend.as_ref()),
            "locate" => cmd_locate(&args, backend.as_ref()),
            "shot" => cmd_shot(&args, backend.as_ref()),
            "record" => cmd_record(&args, backend.as_ref()),
            "gif" => cmd_gif(&args, backend.as_ref()),
            "info" => cmd_info(&args, backend.as_ref()),
            _ => Err(format!("未知命令 {}", args.cmd)),
        }
    })();
    if let Err(e) = result {
        if args.json {
            println!("{}", serde_json::json!({"error": e}));
        } else {
            eprintln!("error: {e}");
        }
        std::process::exit(1);
    }
}
