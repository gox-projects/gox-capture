"""平台后端：为 Linux/X11、Windows、macOS 提供统一窗口观测接口。"""
from __future__ import annotations

import sys
from typing import Optional

from ..models import ScreenInfo, WindowInfo
from ..util import which


class WindowBackend:
    """窗口观测后端抽象基类。子类实现 list_windows / screen_info。"""

    name = "base"

    def is_available(self) -> bool:
        return True

    def list_windows(self, *, include_invisible: bool = False) -> list[WindowInfo]:
        raise NotImplementedError

    def screen_info(self) -> ScreenInfo:
        raise NotImplementedError

    def capabilities(self) -> dict:
        return {"backend": self.name, "available": self.is_available()}


def detect_backend() -> WindowBackend:
    """根据当前系统选择可用的窗口后端。"""
    platform = sys.platform
    if platform.startswith("linux"):
        from .x11 import X11Backend
        return X11Backend()
    if platform == "win32":
        from .windows import WindowsBackend
        return WindowsBackend()
    if platform == "darwin":
        from .macos import MacOSBackend
        return MacOSBackend()
    raise RuntimeError(f"不支持的操作系统: {platform}")


def available_backends() -> list[str]:
    names = ["x11", "windows", "macos"]
    return names
