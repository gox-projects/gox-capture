//! gxinspect：读取 probe 快照 JSON，归一化为元素树，供 DevTools 风格页面展示。
//!
//! 支持的输入格式：
//!   1. 单个 Snapshot：{ backend, viewport, tree: [...], png?, ... }
//!   2. FlowResult：{ snapshots: { "label": Snapshot, ... }, ... }
//!      —— 可用 --snapshot LABEL 选择，否则取第一个含 tree 的。
//!   3. 裸 TreeNode 森林：[ {...}, ... ]
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 盒模型四边 [top,right,bottom,left]（逻辑像素），供前端 Computed 色块展示。
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BoxModel {
    pub padding: [f64; 4],
    pub border: [f64; 4],
    pub margin: [f64; 4],
}

fn parse_edges(v: Option<&Value>) -> [f64; 4] {
    let Some(arr) = v.and_then(Value::as_array) else { return [0.0; 4]; };
    let mut out = [0.0; 4];
    for (i, e) in arr.iter().take(4).enumerate() {
        out[i] = e.as_f64().unwrap_or(0.0);
    }
    out
}

fn parse_box_model(v: Option<&Value>) -> Option<BoxModel> {
    let obj = v?.as_object()?;
    Some(BoxModel {
        padding: parse_edges(obj.get("padding")),
        border: parse_edges(obj.get("border")),
        margin: parse_edges(obj.get("margin")),
    })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Element {
    pub id: String,
    pub parent: String,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub props: std::collections::BTreeMap<String, String>,
    pub rect: Option<Rect>,
    pub clip: Option<Rect>,
    #[serde(rename = "box", skip_serializing_if = "Option::is_none")]
    pub box_model: Option<BoxModel>,
    pub children: Vec<Element>,
    // 前端用：路径索引（DFS 序号），便于选中与高亮
    pub index: usize,
    pub depth: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Document {
    pub backend: String,
    pub viewport: Rect,
    pub png: String,       // 截图文件路径（相对于快照所在目录），空则无图
    pub tree: Vec<Element>,
    pub node_count: usize,
    pub warnings: Vec<String>,
}

/// 快照解析结果
pub struct Loaded {
    pub doc: Document,
    pub base_dir: std::path::PathBuf,
}

fn parse_rect(v: Option<&Value>) -> Option<Rect> {
    let v = v?;
    if !v.is_object() { return None; }
    Some(Rect {
        x: v.get("x").and_then(Value::as_f64).unwrap_or(0.0),
        y: v.get("y").and_then(Value::as_f64).unwrap_or(0.0),
        w: v.get("w").and_then(Value::as_f64).unwrap_or(0.0),
        h: v.get("h").and_then(Value::as_f64).unwrap_or(0.0),
    })
}

fn parse_props(v: Option<&Value>) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    if let Some(obj) = v.and_then(Value::as_object) {
        for (k, val) in obj {
            let s = match val {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            out.insert(k.clone(), s);
        }
    }
    out
}

fn parse_element(v: &Value, index: &mut usize, depth: usize, warnings: &mut Vec<String>) -> Option<Element> {
    let obj = v.as_object()?;
    let id = obj.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let kind = obj.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
    if id.is_empty() && kind.is_empty() && obj.get("children").is_none() {
        warnings.push(format!("深度 {depth} 处节点缺少 id/kind，已跳过"));
        return None;
    }
    let my_index = *index;
    *index += 1;
    let mut children = Vec::new();
    if let Some(arr) = obj.get("children").and_then(Value::as_array) {
        for child in arr {
            if let Some(e) = parse_element(child, index, depth + 1, warnings) {
                children.push(e);
            }
        }
    }
    Some(Element {
        id,
        parent: obj.get("parent").and_then(Value::as_str).unwrap_or("").to_string(),
        kind,
        text: obj.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
        name: obj.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        props: parse_props(obj.get("props")),
        rect: parse_rect(obj.get("rect")),
        clip: parse_rect(obj.get("clip")),
        box_model: parse_box_model(obj.get("box")),
        children,
        index: my_index,
        depth,
    })
}

fn count_elements(nodes: &[Element]) -> usize {
    nodes.iter().map(|e| 1 + count_elements(&e.children)).sum()
}

/// 从 JSON 文本加载快照。snapshot_label: 选 FlowResult.snapshots 中的哪个（空则自动）。
pub fn load(json_text: &str, base_dir: std::path::PathBuf, snapshot_label: &str) -> Result<Loaded, String> {
    let root: Value = serde_json::from_str(json_text)
        .map_err(|e| format!("JSON 解析失败: {e}"))?;

    // 定位含 tree 的快照对象
    let (snap, mut warnings): (&Value, Vec<String>) = if root.is_array() {
        // 裸 TreeNode 森林
        (&Value::Null, Vec::new())
    } else if let Some(snapshots) = root.get("snapshots").and_then(Value::as_object) {
        let chosen = if !snapshot_label.is_empty() {
            snapshots.get(snapshot_label)
                .ok_or_else(|| format!("找不到快照标签 {snapshot_label:?}，可选: {}",
                    snapshots.keys().cloned().collect::<Vec<_>>().join(", ")))?
        } else {
            // 自动选第一个含 tree 的，否则第一个
            snapshots.values()
                .find(|v| v.get("tree").and_then(Value::as_array).is_some())
                .or_else(|| snapshots.values().next())
                .ok_or_else(|| "snapshots 为空".to_string())?
        };
        (chosen, Vec::new())
    } else if root.get("tree").is_some() || root.get("snapshots").is_none() {
        (&root, Vec::new())
    } else {
        return Err("无法识别的快照格式：既不是 Snapshot，也不是 FlowResult，也不是 TreeNode 数组".into());
    };

    let tree_value: &Value = if root.is_array() { &root } else {
        snap.get("tree").ok_or_else(|| "快照缺少 tree 字段（请用 -with_tree 生成）".to_string())?
    };
    let arr = tree_value.as_array()
        .ok_or_else(|| "tree 字段必须是数组".to_string())?;

    let mut index = 0usize;
    let mut tree = Vec::new();
    for node in arr {
        if let Some(e) = parse_element(node, &mut index, 0, &mut warnings) {
            tree.push(e);
        }
    }
    if tree.is_empty() {
        return Err("元素树为空（快照可能没有 with_tree=true）".into());
    }

    let backend = snap.get("backend").and_then(Value::as_str).unwrap_or("unknown").to_string();
    let viewport = parse_rect(snap.get("viewport")).unwrap_or(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
    let png = snap.get("png").and_then(Value::as_str)
        .or_else(|| snap.get("PNGPath").and_then(Value::as_str))
        .unwrap_or("").to_string();
    if png.is_empty() {
        warnings.push("快照没有截图路径，页面将只显示元素树（无高亮叠加）".into());
    }

    Ok(Loaded {
        doc: Document {
            backend,
            viewport,
            png,
            node_count: count_elements(&tree),
            tree,
            warnings,
        },
        base_dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"{
        "backend": "skia",
        "viewport": {"x":0,"y":0,"w":800,"h":600},
        "tree": [
            {"id":"1","kind":"div","name":"root","rect":{"x":0,"y":0,"w":800,"h":600},
             "props":{"bg":"#0f172a"},
             "children":[
                {"id":"2","parent":"1","kind":"text","text":"Hi","rect":{"x":10,"y":10,"w":30,"h":20}},
                {"id":"3","parent":"1","kind":"div","name":"btn","rect":{"x":10,"y":40,"w":80,"h":30}}
             ]}
        ],
        "png": "shot.png"
    }"##;

    #[test]
    fn parse_snapshot() {
        let loaded = load(SAMPLE, "/tmp".into(), "").unwrap();
        assert_eq!(loaded.doc.backend, "skia");
        assert_eq!(loaded.doc.viewport.w, 800.0);
        assert_eq!(loaded.doc.node_count, 3);
        assert_eq!(loaded.doc.tree[0].name, "root");
        assert_eq!(loaded.doc.tree[0].children[0].text, "Hi");
        assert_eq!(loaded.doc.tree[0].children[1].name, "btn");
        assert_eq!(loaded.doc.png, "shot.png");
        assert_eq!(loaded.doc.tree[0].children[1].index, 2);
    }

    #[test]
    fn parse_flow_result() {
        let flow = r#"{
            "snapshots": {
                "begin": {"backend":"skia","tree":[{"id":"a","kind":"div"}]},
                "after": {"backend":"skia","tree":[{"id":"b","kind":"span"}]}
            }
        }"#;
        let loaded = load(flow, "/tmp".into(), "after").unwrap();
        assert_eq!(loaded.doc.tree[0].id, "b");
        assert_eq!(loaded.doc.tree[0].kind, "span");
        let loaded = load(flow, "/tmp".into(), "begin").unwrap();
        assert_eq!(loaded.doc.tree[0].id, "a");
        // 自动模式：snapshots 是 BTreeMap（按 key 排序），顺序不保证；只断言选中了有效树
        let auto = load(flow, "/tmp".into(), "").unwrap();
        assert_eq!(auto.doc.node_count, 1);
        assert!(["a", "b"].contains(&auto.doc.tree[0].id.as_str()));
        assert!(load(flow, "/tmp".into(), "missing").is_err());
    }

    #[test]
    fn parse_bare_forest() {
        let json = r#"[{"id":"x","kind":"div","children":[{"id":"y","kind":"text","text":"T"}]}]"#;
        let loaded = load(json, "/tmp".into(), "").unwrap();
        assert_eq!(loaded.doc.node_count, 2);
        assert_eq!(loaded.doc.backend, "unknown");
    }

    #[test]
    fn parse_props_types() {
        let json = r#"{"tree":[{"id":"1","kind":"div","props":{"a":"x","b":2,"c":true,"d":null}}]}"#;
        let loaded = load(json, "/tmp".into(), "").unwrap();
        let p = &loaded.doc.tree[0].props;
        assert_eq!(p.get("a").unwrap(), "x");
        assert_eq!(p.get("b").unwrap(), "2");
        assert_eq!(p.get("c").unwrap(), "true");
        assert_eq!(p.get("d").unwrap(), "");
    }

    #[test]
    fn parse_box_model() {
        let json = r#"{"tree":[{"id":"1","kind":"div",
            "box":{"padding":[10,12,10,12],"border":[1,1,1,1],"margin":[5,6,5,6]}}]}"#;
        let loaded = load(json, "/tmp".into(), "").unwrap();
        let bm = loaded.doc.tree[0].box_model.as_ref().unwrap();
        assert_eq!(bm.padding, [10.0, 12.0, 10.0, 12.0]);
        assert_eq!(bm.border, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(bm.margin, [5.0, 6.0, 5.0, 6.0]);
        // 序列化回页面时字段名为 box
        let v = serde_json::to_value(&loaded.doc).unwrap();
        assert!(v["tree"][0]["box"].is_object());
        assert!(v["tree"][0].get("box_model").is_none());
    }

    #[test]
    fn missing_tree_errors() {
        assert!(load(r#"{"backend":"skia"}"#, "/tmp".into(), "").is_err());
        assert!(load("not json", "/tmp".into(), "").is_err());
    }
}
