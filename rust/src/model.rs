//! 核心数据模型与坐标解析。
//! 坐标语义两套：绝对屏幕坐标、相对窗口坐标。
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[allow(dead_code)] // 几何工具方法：部分供测试/后续扩展使用
impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        // 归一化负宽高
        let (x, w) = if w < 0 { (x + w, -w) } else { (x, w) };
        let (y, h) = if h < 0 { (y + h, -h) } else { (y, h) };
        Self { x, y, w: w as u32, h: h as u32 }
    }

    pub fn x2(&self) -> i32 { self.x + self.w as i32 }
    pub fn y2(&self) -> i32 { self.y + self.h as i32 }

    pub fn valid(&self) -> bool { self.w > 0 && self.h > 0 }
    pub fn area(&self) -> u64 { self.w as u64 * self.h as u64 }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x2() && y >= self.y && y < self.y2()
    }

    pub fn offset(&self, dx: i32, dy: i32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, ..*self }
    }

    pub fn relative_to(&self, base: &Rect) -> Self {
        Self { x: self.x - base.x, y: self.y - base.y, ..*self }
    }

    pub fn intersect(&self, other: &Rect) -> Option<Self> {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = self.x2().min(other.x2());
        let y2 = self.y2().min(other.y2());
        if x2 <= x1 || y2 <= y1 { return None; }
        Some(Rect::new(x1, y1, x2 - x1, y2 - y1))
    }

    pub fn clamp_to(&self, bounds: &Rect) -> Self {
        self.intersect(bounds).unwrap_or(Rect { x: 0, y: 0, w: 0, h: 0 })
    }

    pub fn from_xyxy(x1: i32, y1: i32, x2: i32, y2: i32) -> Self {
        Rect::new(x1, y1, x2 - x1, y2 - y1)
    }

    pub fn to_xywh(&self) -> (i32, i32, u32, u32) { (self.x, self.y, self.w, self.h) }
}

impl std::fmt::Display for Rect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{},{} {}x{}", self.x, self.y, self.w, self.h)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowInfo {
    pub id: String,
    pub title: String,
    pub rect: Rect,
    pub pid: Option<u32>,
    pub process_name: String,
    pub visible: bool,
    #[serde(skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub extra: std::collections::HashMap<String, serde_json::Value>,
}

impl WindowInfo {
    pub fn matches(&self, name: &str, pid: Option<u32>, wid: &str) -> bool {
        if let Some(p) = pid {
            if self.pid != Some(p) { return false; }
        }
        if !wid.is_empty() && self.id != wid { return false; }
        if !name.is_empty() {
            let needle = name.to_lowercase();
            let hay = format!("{} {}", self.title, self.process_name).to_lowercase();
            if !hay.contains(&needle) { return false; }
        }
        true
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorInfo {
    pub rect: Rect,
    pub name: String,
    pub primary: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenInfo {
    pub width: u32,
    pub height: u32,
    pub bounds: Rect,
    pub monitors: Vec<MonitorInfo>,
    pub scale_factor: f32,
}

/// 解析 X,Y,W,H / WxH+X+Y
pub fn parse_rect(s: &str) -> Result<Rect, String> {
    let s = s.trim();
    if s.contains('x') && s.contains('+') {
        let (size, pos) = s.split_once('+').ok_or_else(|| format!("无法解析矩形 {s:?}"))?;
        let mut wh = size.split('x');
        let w: i32 = wh.next().and_then(|v| v.parse().ok()).ok_or_else(|| format!("无法解析 {s:?}"))?;
        let h: i32 = wh.next().and_then(|v| v.parse().ok()).ok_or_else(|| format!("无法解析 {s:?}"))?;
        let mut xy = pos.split('+');
        let x: i32 = xy.next().and_then(|v| v.parse().ok()).ok_or_else(|| format!("无法解析 {s:?}"))?;
        let y: i32 = xy.next().and_then(|v| v.parse().ok()).ok_or_else(|| format!("无法解析 {s:?}"))?;
        if w <= 0 || h <= 0 { return Err(format!("矩形宽高必须为正: {s:?}")); }
        return Ok(Rect::new(x, y, w, h));
    }
    let parts: Vec<&str> = s.split(',').map(|p| p.trim()).collect();
    if parts.len() != 4 { return Err(format!("无法解析矩形 {s:?}（期望 X,Y,W,H）")); }
    let mut nums = [0i32; 4];
    for (i, p) in parts.iter().enumerate() {
        nums[i] = p.parse().map_err(|_| format!("矩形坐标必须是整数: {s:?}"))?;
    }
    if nums[2] <= 0 || nums[3] <= 0 { return Err(format!("矩形宽高必须为正: {s:?}")); }
    Ok(Rect::new(nums[0], nums[1], nums[2], nums[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_xywh_and_xyxy() {
        let r = Rect::new(10, 20, 100, 50);
        assert_eq!(r.to_xywh(), (10, 20, 100, 50));
        assert_eq!((r.x2(), r.y2()), (110, 70));
    }

    #[test]
    fn rect_negative_normalized() {
        assert_eq!(Rect::new(100, 100, -30, -20).to_xywh(), (70, 80, 30, 20));
    }

    #[test]
    fn rect_contains_and_intersect() {
        let r = Rect::new(0, 0, 10, 10);
        assert!(r.contains(0, 0));
        assert!(r.contains(9, 9));
        assert!(!r.contains(10, 10));
        assert_eq!(r.intersect(&Rect::new(5, 5, 10, 10)), Some(Rect::new(5, 5, 5, 5)));
        assert!(r.intersect(&Rect::new(20, 20, 5, 5)).is_none());
    }

    #[test]
    fn rect_offset_relative() {
        let base = Rect::new(100, 200, 800, 600);
        let rel = Rect::new(10, 20, 100, 50);
        let abs = rel.offset(base.x, base.y);
        assert_eq!(abs, Rect::new(110, 220, 100, 50));
        assert_eq!(abs.relative_to(&base), rel);
    }

    #[test]
    fn parse_rect_variants() {
        assert_eq!(parse_rect("1,2,300,400").unwrap(), Rect::new(1, 2, 300, 400));
        assert_eq!(parse_rect(" 1, 2 , 300 , 400 ").unwrap(), Rect::new(1, 2, 300, 400));
        assert_eq!(parse_rect("800x600+10+20").unwrap(), Rect::new(10, 20, 800, 600));
        assert_eq!(parse_rect("-1920,0,1920,1080").unwrap(), Rect::new(-1920, 0, 1920, 1080));
        assert!(parse_rect("1,2,3").is_err());
        assert!(parse_rect("a,b,c,d").is_err());
        assert!(parse_rect("1,2,0,4").is_err());
    }

    #[test]
    fn window_match() {
        let w = WindowInfo {
            id: "123".into(), title: "Untitled - Notepad".into(),
            rect: Rect::new(0, 0, 800, 600), pid: Some(42),
            process_name: "notepad.exe".into(), visible: true,
            extra: Default::default(),
        };
        assert!(w.matches("notepad", None, ""));
        assert!(w.matches("UNTITLED", Some(42), ""));
        assert!(!w.matches("chrome", None, ""));
        assert!(!w.matches("", Some(43), ""));
        assert!(w.matches("", None, "123"));
    }
}
