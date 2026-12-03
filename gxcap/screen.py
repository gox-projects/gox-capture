"""截屏：全屏 / 指定窗口 / 指定坐标区域。

抓屏实现按平台与场景选择：
  * Linux/X11：优先 ffmpeg x11grab 单帧（对 Xvfb/无窗口管理器也可靠），
    退回 PIL ImageGrab（需 X11 支持）。
  * Windows：PIL ImageGrab（基于 GDI，DPI-Aware 下为物理像素）。
  * macOS：系统 screencapture -R x,y,w,h（可靠，支持 Retina），退回 PIL。

坐标语义：
  * 绝对：--rect X,Y,W,H 直接作为屏幕坐标。
  * 窗口：--window/--pid/--id 定位窗口矩形。
  * 相对：--rel X,Y,W,H 相对已定位窗口左上角。
  * 全屏：默认。

所有抓屏先得到「屏幕绝对矩形」，统一交给 _grab(rect) 落盘。
"""
from __future__ import annotations

import os
import subprocess
import sys
from dataclasses import dataclass
from typing import Optional

from PIL import Image

from .models import Rect, ScreenInfo, WindowInfo
from .platform import WindowBackend, detect_backend
from .util import ffmpeg_bin, ensure_parent, run_cmd


@dataclass
class ShotResult:
    path: str
    rect: Rect
    width: int
    height: int
    bytes: int
    source: str  # window | rect | fullscreen

    def to_dict(self) -> dict:
        return {
            "path": self.path, "rect": self.rect.to_dict(),
            "width": self.width, "height": self.height,
            "bytes": self.bytes, "source": self.source,
        }


def resolve_window(backend: WindowBackend, *, name: str = "",
                   pid: Optional[int] = None, wid: str = "") -> WindowInfo:
    """按 名称/PID/ID 定位唯一窗口；找不到或多重匹配给出明确报错。"""
    windows = backend.list_windows()
    matched = [w for w in windows if w.matches(name=name, pid=pid, wid=wid)]
    if not matched:
        desc = _selection_desc(name, pid, wid)
        raise RuntimeError(f"未找到匹配窗口: {desc}（当前可见窗口 {len(windows)} 个）")
    # 面积最大的更可能是主窗口（排除隐藏的小辅助窗）
    matched.sort(key=lambda w: w.rect.area, reverse=True)
    return matched[0]


def resolve_target_rect(backend: WindowBackend, *, name: str = "",
                        pid: Optional[int] = None, wid: str = "",
                        rect: Optional[Rect] = None,
                        rel: Optional[Rect] = None) -> tuple[Rect, str, Optional[WindowInfo]]:
    """统一解析截图/录制目标矩形。

    返回 (绝对屏幕矩形, 来源标签, 匹配到的窗口或 None)。
    """
    window: Optional[WindowInfo] = None
    if name or pid is not None or wid:
        window = resolve_window(backend, name=name, pid=pid, wid=wid)
        base = window.rect
        if rel is not None:
            target = rel.offset(base.x, base.y)
            return target, "window-relative", window
        if rect is not None:
            # 同时给了窗口和绝对坐标：以绝对坐标为准（窗口仅作上下文）
            return rect, "rect", window
        return base, "window", window
    if rel is not None:
        raise RuntimeError("--rel 需要配合 --window / --pid / --id 指定基准窗口")
    if rect is not None:
        return rect, "rect", None
    return backend.screen_info().bounds, "fullscreen", None


def screenshot(rect: Rect, out_path: str, *, source: str = "rect") -> ShotResult:
    """抓取屏幕绝对矩形 rect 并保存为图片。"""
    if not rect.valid:
        raise RuntimeError(f"无效截图区域: {rect}")
    ensure_parent(out_path)
    ext = os.path.splitext(out_path)[1].lower() or ".png"
    img = _grab(rect)
    fmt = "PNG"
    if ext in (".jpg", ".jpeg"):
        fmt = "JPEG"
        if img.mode in ("RGBA", "P"):
            img = img.convert("RGB")
    img.save(out_path, format=fmt)
    return ShotResult(
        path=os.path.abspath(out_path), rect=rect,
        width=img.width, height=img.height,
        bytes=os.path.getsize(out_path), source=source,
    )


def _grab(rect: Rect) -> Image.Image:
    """按平台抓取绝对矩形。"""
    platform = sys.platform
    if platform.startswith("linux"):
        return _grab_ffmpeg_x11(rect)
    if platform == "win32":
        return _grab_pil(rect)
    if platform == "darwin":
        return _grab_macos(rect)
    raise RuntimeError(f"不支持的平台: {platform}")


def _grab_ffmpeg_x11(rect: Rect) -> Image.Image:
    """ffmpeg x11grab 抓单帧，直接输出到 pipe 读 PNG。"""
    ff = ffmpeg_bin()
    display = os.environ.get("DISPLAY", ":0")
    # x11grab 的 -video_size 与 -i 的 offset 组合截取指定区域。
    cmd = [
        ff, "-hide_banner", "-loglevel", "error",
        "-f", "x11grab",
        "-video_size", f"{rect.w}x{rect.h}",
        "-draw_mouse", "0",
        "-i", f"{display}+{rect.x},{rect.y}",
        "-frames:v", "1",
        "-f", "image2pipe", "-vcodec", "png", "-",
    ]
    cp = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30)
    if cp.returncode != 0 or not cp.stdout:
        # 退回 PIL（某些 X 环境 x11grab offset 不被接受）
        try:
            return _grab_pil(rect)
        except Exception as exc:  # noqa: BLE001
            raise RuntimeError(
                f"x11grab 截图失败: {cp.stderr.decode('utf-8', 'replace').strip()}; "
                f"PIL 回退也失败: {exc}"
            ) from exc
    import io
    return Image.open(io.BytesIO(cp.stdout)).convert("RGBA")


def _grab_pil(rect: Rect) -> Image.Image:
    from PIL import ImageGrab
    img = ImageGrab.grab(bbox=(rect.x, rect.y, rect.x2, rect.y2), all_screens=True)
    return img.convert("RGBA")


def _grab_macos(rect: Rect) -> Image.Image:
    import tempfile
    fd, tmp = tempfile.mkstemp(suffix=".png")
    os.close(fd)
    try:
        run_cmd([
            "screencapture", "-x", "-m", "-R",
            f"{rect.x},{rect.y},{rect.w},{rect.h}", tmp,
        ], timeout=30, check=True)
        with Image.open(tmp) as img:
            return img.convert("RGBA")
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)


def _selection_desc(name: str, pid: Optional[int], wid: str) -> str:
    parts = []
    if name:
        parts.append(f"name~{name}")
    if pid is not None:
        parts.append(f"pid={pid}")
    if wid:
        parts.append(f"id={wid}")
    return ", ".join(parts) or "(未指定)"
