//! 连接运行中 GoX 应用的 inspectbridge（Go 侧本地 TCP 调试服务）。
//!
//! 关键语义：**保持一条长连接**。bridge 在连接断开时自动清除应用侧蒙层——
//! 所以 gxinspect 关掉 = 本 Agent drop = 连接断 = 蒙层消失，正是要的联动效果。
//! 若每次点选都新建连接，select 后立即断开会立刻清掉蒙层，故必须复用连接。
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;

/// 到运行中应用的调试连接。
pub struct Agent {
    reader: std::sync::Mutex<BufReader<TcpStream>>,
    writer: std::sync::Mutex<TcpStream>,
    pub addr: String,
}

impl Agent {
    /// 连接 agent 地址并握手（发 ping）。失败返回错误。
    pub fn connect(addr: &str) -> Result<Self, String> {
        let stream = TcpStream::connect(addr)
            .map_err(|e| format!("连接 {addr} 失败: {e}（应用是否以 inspector 模式启动？）"))?;
        stream.set_nodelay(true).ok();
        let writer = stream.try_clone().map_err(|e| e.to_string())?;
        let reader = BufReader::new(stream);
        let mut agent = Agent { reader: std::sync::Mutex::new(reader), writer: std::sync::Mutex::new(writer), addr: addr.into() };
        agent.raw("{\"cmd\":\"ping\"}")?;
        Ok(agent)
    }

    /// 发一条请求并读一行响应（持有 reader 锁期间完成，保证同一连接上的
    /// 请求-响应严格配对）。
    fn raw(&self, req: &str) -> Result<serde_json::Value, String> {
        let mut w = self.writer.lock().map_err(|e| e.to_string())?;
        w.write_all(req.as_bytes()).map_err(|e| format!("发送失败: {e}"))?;
        w.write_all(b"\n").map_err(|e| e.to_string())?;
        w.flush().map_err(|e| e.to_string())?;
        drop(w);
        let mut r = self.reader.lock().map_err(|e| e.to_string())?;
        let mut line = String::new();
        let n = r.read_line(&mut line).map_err(|e| format!("读取响应失败: {e}"))?;
        if n == 0 {
            return Err("连接已关闭（应用退出？）".into());
        }
        let v: serde_json::Value = serde_json::from_str(line.trim())
            .map_err(|e| format!("响应不是 JSON: {e}"))?;
        Ok(v)
    }

    /// 拉取全部节点盒。
    pub fn boxes(&self) -> Result<serde_json::Value, String> {
        self.raw("{\"cmd\":\"boxes\"}")
    }

    /// 高亮节点（nid 字符串）。
    pub fn select(&self, node: &str) -> Result<bool, String> {
        let req = serde_json::json!({"cmd":"select","node":node}).to_string();
        let resp = self.raw(&req)?;
        Ok(resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false))
    }

    /// 清除蒙层。
    pub fn clear(&self) -> Result<(), String> {
        self.raw("{\"cmd\":\"clear\"}")?;
        Ok(())
    }

    /// 增量拉取应用日志（seq > since）。返回 {"ok":true,"logs":[...]}。
    pub fn logs(&self, since: u64) -> Result<serde_json::Value, String> {
        let req = serde_json::json!({"cmd":"logs","since":since}).to_string();
        self.raw(&req)
    }

    /// 拉取最近 N 帧性能采样。返回 {"enabled":bool,"summary":{..},"frames":[...]}。
    pub fn perf(&self, limit: u32) -> Result<serde_json::Value, String> {
        let req = serde_json::json!({"cmd":"perf","limit":limit}).to_string();
        self.raw(&req)
    }

    /// 拉取最近 N 个内存样本（RSS / 节点数 + Go 堆）。
    /// 返回 {"enabled":bool,"summary":{..},"samples":[...],"go":{..}}。
    pub fn mem(&self, limit: u32) -> Result<serde_json::Value, String> {
        let req = serde_json::json!({"cmd":"mem","limit":limit}).to_string();
        self.raw(&req)
    }

    /// 开关重绘闪烁（变化节点闪绿淡出）。返回 {"ok":true,"on":bool}。
    pub fn repaint(&self, on: bool) -> Result<serde_json::Value, String> {
        let req = serde_json::json!({"cmd":"repaint","on":on}).to_string();
        self.raw(&req)
    }

    /// 读节点生效属性。返回 {"ok":true,"node":..,"props":{..}}。
    pub fn props(&self, node: &str) -> Result<serde_json::Value, String> {
        let req = serde_json::json!({"cmd":"props","node":node}).to_string();
        self.raw(&req)
    }

    /// 实时编辑节点属性。返回 {"ok":bool,"node":..,"key":..,"value":..}。
    pub fn set_prop(&self, node: &str, key: &str, value: &str) -> Result<serde_json::Value, String> {
        let req = serde_json::json!({"cmd":"setprop","node":node,"key":key,"value":value}).to_string();
        self.raw(&req)
    }

    /// 撤销单个属性编辑。
    pub fn clear_prop(&self, node: &str, key: &str) -> Result<serde_json::Value, String> {
        let req = serde_json::json!({"cmd":"clearprop","node":node,"key":key}).to_string();
        self.raw(&req)
    }

    /// 撤销全部属性编辑。
    pub fn clear_all_props(&self) -> Result<serde_json::Value, String> {
        self.raw("{\"cmd\":\"clearallprops\"}")
    }
}

/// 扫描本机默认位置，返回所有运行实例的 (pid, addr)。与 Go 侧 Discover 对齐。
pub fn discover() -> Vec<(i32, String)> {
    let mut out = Vec::new();
    let mut scan = |dir: &std::path::Path| {
        let Ok(entries) = std::fs::read_dir(dir) else { return; };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if (!name.starts_with("gox-inspect-") && !name.starts_with("inspect-")) || !name.ends_with(".addr") {
                continue;
            }
            let Ok(addr) = std::fs::read_to_string(e.path()) else { continue; };
            let addr = addr.trim().to_string();
            if addr.is_empty() { continue; }
            let pid_part = name.trim_start_matches("gox-inspect-").trim_start_matches("inspect-").trim_end_matches(".addr");
            let pid = pid_part.parse().unwrap_or(0);
            out.push((pid, addr));
        }
    };
    if let Ok(d) = std::env::var("XDG_RUNTIME_DIR") {
        scan(std::path::Path::new(&d));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let gox_dir = std::path::Path::new(&home).join(".gox");
        scan(&gox_dir);
    }
    out.sort_by_key(|x| x.0);
    out
}

/// 把 bridge 返回的 boxes JSON 转成 inspect::load 可吃的快照 JSON。
/// bridge boxes 字段：nid/label/testid/kind/class/data-line/x/y/w/h。
/// 没有父子结构，全部铺成 root 的子节点；name 取 label 或 kind，便于树里辨认。
pub fn snapshot_from_boxes(boxes_json: &str) -> Result<(String, String), String> {
    let v: serde_json::Value = serde_json::from_str(boxes_json).map_err(|e| e.to_string())?;
    let w = v.get("w").and_then(|x| x.as_f64()).unwrap_or(800.0);
    let h = v.get("h").and_then(|x| x.as_f64()).unwrap_or(600.0);
    let boxes = v.get("boxes").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    if boxes.is_empty() {
        return Err("应用未返回任何节点盒（窗口是否已渲染首帧？）".into());
    }
    let mut tree = Vec::new();
    for b in boxes {
        let nid = b.get("nid").and_then(|x| x.as_u64()).unwrap_or(0);
        let kind = b.get("kind").and_then(|x| x.as_str()).unwrap_or("div").to_string();
        let label = b.get("label").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let rect = serde_json::json!({
            "x": b.get("x").and_then(|x| x.as_f64()).unwrap_or(0.0),
            "y": b.get("y").and_then(|x| x.as_f64()).unwrap_or(0.0),
            "w": b.get("w").and_then(|x| x.as_f64()).unwrap_or(0.0),
            "h": b.get("h").and_then(|x| x.as_f64()).unwrap_or(0.0),
        });
        // 盒模型四边（来自 Rust debug_boxes_json），供前端属性面板画 Computed 色块。
        let edges = |k: &str| -> serde_json::Value {
            b.get(k).and_then(|x| x.as_array()).map(|a| serde_json::json!(
                a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect::<Vec<f64>>()
            )).unwrap_or(serde_json::json!([0.0,0.0,0.0,0.0]))
        };
        let box_model = serde_json::json!({
            "padding": edges("padding"),
            "border": edges("border"),
            "margin": edges("margin"),
        });
        // 完整属性：后端 debug_boxes_json 已导出 props（含编辑覆盖后的生效值），
        // 供前端属性面板展示与实时编辑。非 live 快照走 inspect.rs 的 parse_props。
        let props = b.get("props").cloned().unwrap_or(serde_json::json!({}));
        tree.push(serde_json::json!({
            "id": nid.to_string(),
            "kind": kind,
            "name": label,
            "props": props,
            "rect": rect,
            "box": box_model,
        }));
    }
    let snap = serde_json::json!({
        "backend": "rust-live",
        "viewport": {"x":0.0,"y":0.0,"w":w,"h":h},
        "tree": [{"id":"root","kind":"window","name":"运行中的应用",
                  "props": {},
                  "rect":{"x":0.0,"y":0.0,"w":w,"h":h},"children":tree}],
    });
    Ok((snap.to_string(), format!("{}×{}", w as i32, h as i32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_to_snapshot() {
        let boxes = r#"{"w":400,"h":300,"boxes":[
            {"nid":1,"kind":"div","label":"root","x":0,"y":0,"w":400,"h":300},
            {"nid":2,"kind":"div","label":"buyBtn","x":50,"y":50,"w":120,"h":80}
        ]}"#;
        let (snap, dims) = snapshot_from_boxes(boxes).unwrap();
        assert_eq!(dims, "400×300");
        let v: serde_json::Value = serde_json::from_str(&snap).unwrap();
        let kids = v["tree"][0]["children"].as_array().unwrap();
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[1]["id"], "2");
        assert_eq!(kids[1]["name"], "buyBtn");
        assert_eq!(kids[1]["rect"]["w"], 120.0);
        // 缺失盒模型字段时回落为全 0，前端不会报错。
        assert_eq!(kids[1]["box"]["padding"], serde_json::json!([0.0,0.0,0.0,0.0]));
    }

    #[test]
    fn boxes_to_snapshot_with_box_model() {
        let boxes = r#"{"w":400,"h":300,"boxes":[
            {"nid":2,"kind":"div","label":"buyBtn","x":50,"y":50,"w":120,"h":80,
             "padding":[10,12,10,12],"border":[1,1,1,1],"margin":[5,5,5,5]}
        ]}"#;
        let (snap, _) = snapshot_from_boxes(boxes).unwrap();
        let v: serde_json::Value = serde_json::from_str(&snap).unwrap();
        let kid = &v["tree"][0]["children"][0];
        assert_eq!(kid["box"]["padding"], serde_json::json!([10.0,12.0,10.0,12.0]));
        assert_eq!(kid["box"]["border"], serde_json::json!([1.0,1.0,1.0,1.0]));
        assert_eq!(kid["box"]["margin"], serde_json::json!([5.0,5.0,5.0,5.0]));
    }
}
