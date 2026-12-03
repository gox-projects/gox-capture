"""核心数据模型：Rect / WindowInfo / 坐标解析。

坐标语义（两套，明确区分，避免混淆）：
  * 绝对屏幕坐标：以虚拟桌面左上角为原点，多显示器时可含负坐标。
  * 相对窗口坐标：以目标窗口客户区/框架左上角为原点，用于「窗口内某块区域」。
"""
from __future__ import annotations

from dataclasses import dataclass, field, asdict
from typing import Any, Optional


@dataclass(frozen=True)
class Rect:
    """轴对齐矩形。x/y 为左上角，w/h 为宽高（像素，物理像素）。"""

    x: int
    y: int
    w: int
    h: int

    def __post_init__(self):
        # 归一化：允许传入负宽高，统一转成非负。
        if self.w < 0:
            object.__setattr__(self, "x", self.x + self.w)
            object.__setattr__(self, "w", -self.w)
        if self.h < 0:
            object.__setattr__(self, "y", self.y + self.h)
            object.__setattr__(self, "h", -self.h)

    @property
    def x2(self) -> int:
        return self.x + self.w

    @property
    def y2(self) -> int:
        return self.y + self.h

    @property
    def center(self) -> tuple[int, int]:
        return (self.x + self.w // 2, self.y + self.h // 2)

    @property
    def area(self) -> int:
        return self.w * self.h

    @property
    def valid(self) -> bool:
        return self.w > 0 and self.h > 0

    def contains(self, x: int, y: int) -> bool:
        return self.x <= x < self.x2 and self.y <= y < self.y2

    def relative_to(self, base: "Rect") -> "Rect":
        """把绝对矩形转成相对 base 的坐标。"""
        return Rect(self.x - base.x, self.y - base.y, self.w, self.h)

    def offset(self, dx: int, dy: int) -> "Rect":
        return Rect(self.x + dx, self.y + dy, self.w, self.h)

    def intersect(self, other: "Rect") -> Optional["Rect"]:
        x1, y1 = max(self.x, other.x), max(self.y, other.y)
        x2, y2 = min(self.x2, other.x2), min(self.y2, other.y2)
        if x2 <= x1 or y2 <= y1:
            return None
        return Rect(x1, y1, x2 - x1, y2 - y1)

    def clamp_to(self, bounds: "Rect") -> "Rect":
        """裁剪到 bounds 内，返回交集；无交集返回零面积 Rect。"""
        return self.intersect(bounds) or Rect(0, 0, 0, 0)

    def to_xywh(self) -> tuple[int, int, int, int]:
        return (self.x, self.y, self.w, self.h)

    def to_xyxy(self) -> tuple[int, int, int, int]:
        return (self.x, self.y, self.x2, self.y2)

    def to_dict(self) -> dict[str, int]:
        return {"x": self.x, "y": self.y, "w": self.w, "h": self.h}

    @classmethod
    def from_xyxy(cls, x1: int, y1: int, x2: int, y2: int) -> "Rect":
        return cls(x1, y1, x2 - x1, y2 - y1)

    def __str__(self) -> str:
        return f"{self.x},{self.y} {self.w}x{self.h}"


@dataclass
class WindowInfo:
    """一个桌面窗口的观测信息。"""

    id: str                          # 平台原生窗口 ID（字符串化，避免溢出）
    title: str                       # 窗口标题
    rect: Rect                       # 绝对屏幕坐标矩形
    pid: Optional[int] = None        # 所属进程 PID
    process_name: str = ""           # 进程名（如 chrome / desktop-demo）
    visible: bool = True
    extra: dict[str, Any] = field(default_factory=dict)

    def to_dict(self) -> dict[str, Any]:
        d = asdict(self)
        d["rect"] = self.rect.to_dict()
        return d

    def matches(self, *, name: str = "", pid: Optional[int] = None,
                wid: str = "") -> bool:
        """按 名称子串 / PID / 窗口 ID 匹配（名称大小写不敏感）。"""
        if pid is not None and self.pid != pid:
            return False
        if wid and str(self.id) != str(wid):
            return False
        if name:
            needle = name.lower()
            hay = f"{self.title} {self.process_name}".lower()
            if needle not in hay:
                return False
        return True


@dataclass
class ScreenInfo:
    """虚拟桌面整体信息。"""

    width: int
    height: int
    bounds: Rect
    monitors: list[dict[str, Any]] = field(default_factory=list)
    scale_factor: float = 1.0

    def to_dict(self) -> dict[str, Any]:
        return {
            "width": self.width,
            "height": self.height,
            "bounds": self.bounds.to_dict(),
            "monitors": self.monitors,
            "scale_factor": self.scale_factor,
        }


def parse_rect_arg(value: str) -> Rect:
    """解析 CLI 的坐标串。

    支持：
      X,Y,W,H      绝对/相对矩形（宽高语义）
      X1,Y1,X2,Y2  由 --rect-xyxy 走的另一个解析器
      WxH+X+Y      ImageMagick 风格
    """
    value = value.strip()
    if "x" in value and "+" in value:
        # WxH+X+Y
        try:
            size, pos = value.split("+", 1)
            w, h = (int(v) for v in size.lower().split("x"))
            x, y = (int(v) for v in pos.split("+"))
            return Rect(x, y, w, h)
        except Exception as exc:  # noqa: BLE001
            raise ValueError(f"无法解析矩形 {value!r}（期望 WxH+X+Y）") from exc
    parts = [p.strip() for p in value.replace(" ", "").split(",")]
    if len(parts) != 4:
        raise ValueError(f"无法解析矩形 {value!r}（期望 X,Y,W,H）")
    try:
        x, y, w, h = (int(p) for p in parts)
    except ValueError as exc:
        raise ValueError(f"矩形坐标必须是整数: {value!r}") from exc
    if w <= 0 or h <= 0:
        raise ValueError(f"矩形宽高必须为正数: {value!r}")
    return Rect(x, y, w, h)


def parse_xyxy_arg(value: str) -> Rect:
    """解析 X1,Y1,X2,Y2 为 Rect。"""
    parts = [p.strip() for p in value.replace(" ", "").split(",")]
    if len(parts) != 4:
        raise ValueError(f"无法解析坐标 {value!r}（期望 X1,Y1,X2,Y2）")
    try:
        x1, y1, x2, y2 = (int(p) for p in parts)
    except ValueError as exc:
        raise ValueError(f"坐标必须是整数: {value!r}") from exc
    return Rect.from_xyxy(x1, y1, x2, y2)
