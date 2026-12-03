"""录制视频与 GIF：基于 ffmpeg，支持全屏 / 窗口 / 指定坐标区域。

视频：ffmpeg x11grab(Linux) / gdigrab(Windows) / avfoundation(macOS) → H.264/MP4。
GIF：先录 MP4 → 两段式 palettegen/paletteuse（色彩优于单段），可缩放宽度。
区域录制与截屏共用 resolve_target_rect 的语义。
"""
from __future__ import annotations

import os
import subprocess
import sys
from dataclasses import dataclass
from typing import Optional

from .models import Rect
from .platform import detect_backend
from .screen import resolve_target_rect
from .util import ffmpeg_bin, ensure_parent, run_cmd, which


@dataclass
class RecordResult:
    path: str
    rect: Rect
    fps: int
    duration: float
    bytes: int
    codec: str
    source: str
    frames: int = 0

    def to_dict(self) -> dict:
        return {
            "path": self.path, "rect": self.rect.to_dict(),
            "fps": self.fps, "duration": self.duration,
            "bytes": self.bytes, "codec": self.codec,
            "source": self.source, "frames": self.frames,
        }


@dataclass
class CaptureSpec:
    """录制输入源（平台相关）。"""

    input_args: list[str]
    width: int
    height: int
    offset_x: int = 0
    offset_y: int = 0


def build_capture_spec(rect: Rect, fps: int, *, show_mouse: bool = True) -> CaptureSpec:
    """根据平台构造 ffmpeg 输入参数。"""
    platform = sys.platform
    if platform.startswith("linux"):
        display = os.environ.get("DISPLAY", ":0")
        args = [
            "-f", "x11grab", "-framerate", str(fps),
            "-video_size", f"{rect.w}x{rect.h}",
            "-draw_mouse", "1" if show_mouse else "0",
            "-i", f"{display}+{rect.x},{rect.y}",
        ]
        return CaptureSpec(args, rect.w, rect.h, rect.x, rect.y)
    if platform == "win32":
        # gdigrab 的 offset 用 -offset_x/-offset_y，区域用 -video_size。
        args = [
            "-f", "gdigrab", "-framerate", str(fps),
            "-offset_x", str(rect.x), "-offset_y", str(rect.y),
            "-video_size", f"{rect.w}x{rect.h}",
            "-draw_mouse", "1" if show_mouse else "0",
            "-i", "desktop",
        ]
        return CaptureSpec(args, rect.w, rect.h, rect.x, rect.y)
    if platform == "darwin":
        # avfoundation 全屏捕捉（指定区域用 -crop 后处理，见 record_video 的 vf）。
        display = _macos_display_index()
        args = [
            "-f", "avfoundation", "-framerate", str(fps),
            "-i", f"{display}:none",
        ]
        return CaptureSpec(args, rect.w, rect.h, rect.x, rect.y)
    raise RuntimeError(f"不支持的平台: {platform}")


def _macos_display_index() -> int:
    # 用 ffprobe 列出 avfoundation 设备，取第一个带屏幕的索引；失败退回 0。
    try:
        cp = subprocess.run(
            [ffmpeg_bin(), "-hide_banner", "-f", "avfoundation",
             "-list_devices", "true", "-i", ""],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=15)
        import re
        m = re.search(r"\[(\d+)\].*Capture screen", cp.stderr)
        if m:
            return int(m.group(1))
    except Exception:  # noqa: BLE001
        pass
    return 0


def _h264_codec() -> list[str]:
    """挑选可用 H.264 编码器，输出 -c:v 参数。"""
    try:
        cp = subprocess.run([ffmpeg_bin(), "-hide_banner", "-encoders"],
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            text=True, timeout=15)
        enc = cp.stdout
        if "libx264" in enc:
            return ["-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p"]
        if "libopenh264" in enc:
            return ["-c:v", "libopenh264", "-b:v", "4M", "-pix_fmt", "yuv420p"]
    except Exception:  # noqa: BLE001
        pass
    # 无 H.264 时退回 mpeg4（几乎所有 ffmpeg 都带）
    return ["-c:v", "mpeg4", "-q:v", "3", "-pix_fmt", "yuv420p"]


def record_video(rect: Rect, out_path: str, *, duration: float = 5.0,
                 fps: int = 30, show_mouse: bool = True,
                 source: str = "rect") -> RecordResult:
    """录制区域视频。"""
    if not rect.valid:
        raise RuntimeError(f"无效录制区域: {rect}")
    ensure_parent(out_path)
    spec = build_capture_spec(rect, fps, show_mouse=show_mouse)
    ff = ffmpeg_bin()
    cmd = [ff, "-y", "-hide_banner", "-loglevel", "error"] + spec.input_args
    # macOS 区域：用 crop 滤镜裁出指定区域
    if sys.platform == "darwin":
        cmd += ["-vf", f"crop={rect.w}:{rect.h}:{rect.x}:{rect.y}"]
    cmd += [
        "-t", f"{duration:.3f}",
    ] + _h264_codec() + [
        "-movflags", "+faststart",
        out_path,
    ]
    cp = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=max(60, duration * 4))
    if cp.returncode != 0 or not os.path.exists(out_path):
        raise RuntimeError(f"录制失败: {cp.stderr.decode('utf-8', 'replace').strip()}")
    frames = int(round(duration * fps))
    return RecordResult(
        path=os.path.abspath(out_path), rect=rect, fps=fps,
        duration=duration, bytes=os.path.getsize(out_path),
        codec=os.path.splitext(out_path)[1].lower().lstrip(".") or "mp4",
        source=source, frames=frames,
    )


def record_gif(rect: Rect, out_path: str, *, duration: float = 3.0,
               fps: int = 15, width: int = 0,
               show_mouse: bool = True, source: str = "rect") -> RecordResult:
    """录制 GIF：先录临时 MP4，再两段式 palette 转 GIF（色彩更准）。"""
    if not rect.valid:
        raise RuntimeError(f"无效录制区域: {rect}")
    ensure_parent(out_path)
    import tempfile
    fd, tmp = tempfile.mkstemp(suffix=".mp4")
    os.close(fd)
    try:
        record_video(rect, tmp, duration=duration, fps=fps,
                     show_mouse=show_mouse, source=source)
        ff = ffmpeg_bin()
        tmp_palette = tmp + ".palette.png"
        # 段1：生成全局调色板
        scale = f"scale={width}:-1:flags=lanczos," if width > 0 else ""
        cmd_gen = [
            ff, "-y", "-hide_banner", "-loglevel", "error", "-i", tmp,
            "-vf", f"{scale}fps={fps},palettegen=stats_mode=diff", tmp_palette,
        ]
        cp = subprocess.run(cmd_gen, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120)
        if cp.returncode != 0:
            raise RuntimeError(f"GIF 调色板生成失败: {cp.stderr.decode('utf-8', 'replace').strip()}")
        # 段2：用调色板编码 GIF
        cmd_use = [
            ff, "-y", "-hide_banner", "-loglevel", "error", "-i", tmp,
            "-i", tmp_palette,
            "-lavfi", f"{scale}fps={fps}[x];[x][1:v]paletteuse=dither=bayer:bayer_scale=3",
            "-loop", "0", out_path,
        ]
        cp = subprocess.run(cmd_use, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120)
        if cp.returncode != 0 or not os.path.exists(out_path):
            raise RuntimeError(f"GIF 编码失败: {cp.stderr.decode('utf-8', 'replace').strip()}")
        return RecordResult(
            path=os.path.abspath(out_path), rect=rect, fps=fps,
            duration=duration, bytes=os.path.getsize(out_path),
            codec="gif", source=source, frames=int(round(duration * fps)),
        )
    finally:
        for p in (tmp, tmp + ".palette.png"):
            if os.path.exists(p):
                os.unlink(p)
