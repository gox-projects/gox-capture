//! gxinspect — GoX 元素检查器（DevTools 风格）。
//!
//! 读取 probe 快照 JSON（含 tree），起本地 HTTP 服务，在浏览器打开 DevTools
//! 风格页面：元素树 + 属性面板 + 截图叠加高亮 + 点击拾取。
//!
//! 用法：
//!   gxinspect snapshot.json                 # 启动服务（默认 127.0.0.1:4777）
//!   gxinspect snapshot.json --label after   # FlowResult 中选指定快照
//!   gxinspect snapshot.json --port 5000 --no-open
use std::path::{Path, PathBuf};

use gxcap::inspect;
use gxcap::inspect_server::Server;

fn print_usage() {
    println!("gxinspect — GoX 元素检查器（DevTools 风格）\n\n\
用法:\n\
  gxinspect <snapshot.json> [选项]\n\n\
选项:\n\
  --label NAME    FlowResult.snapshots 中选中指定标签（默认取第一个含 tree 的）\n\
  --port N        监听端口（默认 4777）\n\
  --bind ADDR     绑定地址（默认 127.0.0.1）\n\
  --no-open       不自动打开浏览器\n\
  --json          只输出归一化后的元素树 JSON，不启动服务\n\
  -h / --help     显示帮助\n\n\
支持的快照格式:\n\
  1. 单个 Snapshot: {{backend, viewport, tree:[...], png?, ...}}\n\
  2. FlowResult:    {{snapshots: {{\"label\": Snapshot, ...}}}}\n\
  3. 裸 TreeNode 森林: [...]\n\n\
提示: 用 gox-probe snapshot/run -with_tree 生成含 tree 的快照。");
}

fn open_browser(url: &str) {
    let (cmd, args): (&str, Vec<&str>) = if cfg!(target_os = "windows") {
        ("cmd", vec!["/C", "start", "", url])
    } else if cfg!(target_os = "macos") {
        ("open", vec![url])
    } else {
        ("xdg-open", vec![url])
    };
    let _ = std::process::Command::new(cmd).args(args).spawn();
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() || argv.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        return;
    }
    let path = PathBuf::from(&argv[0]);
    if !path.exists() {
        eprintln!("error: 文件不存在: {}", path.display());
        std::process::exit(1);
    }

    let mut label = String::new();
    let mut port: u16 = 4777;
    let mut bind = "127.0.0.1".to_string();
    let mut no_open = false;
    let mut json_only = false;

    let mut i = 1;
    while i < argv.len() {
        match argv[i].as_str() {
            "--label" => { label = argv.get(i+1).cloned().unwrap_or_default(); i += 1; }
            "--port" => {
                port = argv.get(i+1).and_then(|s| s.parse().ok()).unwrap_or_else(|| {
                    eprintln!("error: --port 必须是整数"); std::process::exit(1);
                });
                i += 1;
            }
            "--bind" => { bind = argv.get(i+1).cloned().unwrap_or(bind); i += 1; }
            "--no-open" => no_open = true,
            "--json" => json_only = true,
            other => { eprintln!("error: 未知参数 {other}"); std::process::exit(1); }
        }
        i += 1;
    }

    let text = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => { eprintln!("error: 读取 {} 失败: {e}", path.display()); std::process::exit(1); }
    };
    let base_dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| Path::new(".").to_path_buf());

    let loaded = match inspect::load(&text, base_dir, &label) {
        Ok(l) => l,
        Err(e) => { eprintln!("error: {e}"); std::process::exit(1); }
    };

    if json_only {
        println!("{}", serde_json::to_string_pretty(&loaded.doc).unwrap());
        return;
    }

    let meta = format!("后端 {} · {} 节点", loaded.doc.backend, loaded.doc.node_count);
    let bind_addr = format!("{bind}:{port}");
    let server = match Server::start(loaded, &bind_addr) {
        Ok(s) => s,
        Err(e) => { eprintln!("error: {e}"); std::process::exit(1); }
    };
    let url = server.url();
    println!("gxinspect 已启动: {url}");
    println!("{meta} · Ctrl+C 退出");
    if !no_open {
        open_browser(&url);
    }
    // 主线程阻塞等待
    loop { std::thread::sleep(std::time::Duration::from_secs(3600)); }
}
