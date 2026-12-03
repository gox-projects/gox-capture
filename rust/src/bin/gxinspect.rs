//! gxinspect — GoX 元素检查器（DevTools 风格）。
//!
//! 读取 probe 快照 JSON（含 tree），起本地 HTTP 服务，在浏览器打开 DevTools
//! 风格页面：元素树 + 属性面板 + 截图叠加高亮 + 点击拾取。
//!
//! 用法：
//!   gxinspect snapshot.json                 # 启动服务（默认 127.0.0.1:4777）
//!   gxinspect snapshot.json --label after   # FlowResult 中选指定快照
//!   gxinspect --live                        # 联动运行中的应用（自动发现），点元素即在真实画面画蒙层
//!   gxinspect --live --agent 127.0.0.1:xxxx # 指定应用调试地址
//!   gxinspect --list-agents                 # 列出本机运行中的可检查应用
use std::path::{Path, PathBuf};

use gxcap::bridge;
use gxcap::inspect;
use gxcap::inspect_server::Server;

fn print_usage() {
    println!("gxinspect — GoX 元素检查器（DevTools 风格）\n\n\
用法:\n\
  gxinspect <snapshot.json> [选项]\n\
  gxinspect --live [--agent ADDR] [选项]   # 联动运行中的应用，点元素即在真实画面画蒙层\n\
  gxinspect --list-agents                  # 列出本机运行中的可检查应用\n\n\
选项:\n\
  --label NAME    FlowResult.snapshots 中选中指定标签（默认取第一个含 tree 的）\n\
  --live          联动模式：连接运行中的应用（inspector 关掉→蒙层自动消失）\n\
  --agent ADDR    指定应用调试地址（默认自动发现本机实例）\n\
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
    if argv.iter().any(|a| a == "--list-agents") {
        let agents = bridge::discover();
        if agents.is_empty() {
            println!("未发现运行中的可检查应用。应用需以 inspector 模式启动（GX_INSPECT=1）。");
        } else {
            println!("运行中的可检查应用：");
            for (pid, addr) in agents { println!("  pid={pid}  {addr}"); }
        }
        return;
    }

    let mut label = String::new();
    let mut port: u16 = 4777;
    let mut bind = "127.0.0.1".to_string();
    let mut no_open = false;
    let mut json_only = false;
    let mut live = false;
    let mut agent_addr = String::new();
    let mut path: Option<PathBuf> = None;

    let mut i = 0;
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
            "--live" => live = true,
            "--agent" => { agent_addr = argv.get(i+1).cloned().unwrap_or_default(); i += 1; }
            other if other.starts_with("--") => { eprintln!("error: 未知参数 {other}"); std::process::exit(1); }
            other => { path = Some(PathBuf::from(other)); }
        }
        i += 1;
    }

    // live 模式：连运行中的应用 → 拉 boxes → 构造快照 JSON。
    let mut agent: Option<bridge::Agent> = None;
    let (text, base_dir) = if live {
        if agent_addr.is_empty() {
            let agents = bridge::discover();
            agent_addr = match agents.first() {
                Some((_, a)) => a.clone(),
                None => { eprintln!("error: 未发现运行中的应用。用 --list-agents 查看，或应用以 GX_INSPECT=1 启动"); std::process::exit(1); }
            };
            if agents.len() > 1 {
                eprintln!("提示: 发现 {} 个实例，默认连 pid={} 的 {}（用 --agent 指定）", agents.len(), agents[0].0, agent_addr);
            }
        }
        let a = match bridge::Agent::connect(&agent_addr) {
            Ok(a) => a,
            Err(e) => { eprintln!("error: {e}"); std::process::exit(1); }
        };
        let boxes = match a.boxes() {
            Ok(v) => v.to_string(),
            Err(e) => { eprintln!("error: 拉取节点盒失败: {e}"); std::process::exit(1); }
        };
        let (snap, dims) = match bridge::snapshot_from_boxes(&boxes) {
            Ok(v) => v,
            Err(e) => { eprintln!("error: {e}"); std::process::exit(1); }
        };
        println!("联动应用 {agent_addr} · 视口 {dims}");
        agent = Some(a);
        (snap, PathBuf::from("."))
    } else {
        let path = match path {
            Some(p) => p,
            None => { print_usage(); return; }
        };
        if !path.exists() {
            eprintln!("error: 文件不存在: {}", path.display());
            std::process::exit(1);
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => { eprintln!("error: 读取 {} 失败: {e}", path.display()); std::process::exit(1); }
        };
        let base_dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| Path::new(".").to_path_buf());
        (text, base_dir)
    };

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
    let server = match match agent {
        Some(a) => Server::start_live(loaded, &bind_addr, a),
        None => Server::start(loaded, &bind_addr),
    } {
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
