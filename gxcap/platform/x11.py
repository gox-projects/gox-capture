"""Linux/X11 窗口后端：xdotool（枚举/标题/PID）+ xwininfo（几何）+ xrandr（屏幕）。

为什么不用 python-xlib：减少依赖，xdotool/xwininfo/xrandr 是 X11 桌面常见工具，
沙箱与多数发行版可直接 apt 安装。所有解析都基于命令输出的稳定字段。
"""
from __future__ import annotations

import re
from concurrent.futures import ThreadPoolExecutor

from ..models import Rect, ScreenInfo, WindowInfo
from ..util import process_name, run_cmd, which
from . import WindowBackend


class X11Backend(WindowBackend):
    name = "x11"

    def is_available(self) -> bool:
        return bool(which("xdotool") and which("xwininfo") and which("xrandr"))

    def capabilities(self) -> dict:
        cap = super().capabilities()
        cap.update({
            "xdotool": bool(which("xdotool")),
            "xwininfo": bool(which("xwininfo")),
            "xrandr": bool(which("xrandr")),
            "scrot": bool(which("scrot")),
            "import": bool(which("import")),
        })
        return cap

    # ---------- 窗口枚举 ----------
    def list_windows(self, *, include_invisible: bool = False) -> list[WindowInfo]:
        if not self.is_available():
            raise RuntimeError("X11 后端不可用：需要 xdotool / xwininfo / xrandr")

        flag = "--all" if include_invisible else "--onlyvisible"
        cp = run_cmd(["xdotool", "search", flag, "--name", ""])
        ids: list[str] = []
        for line in cp.stdout.splitlines():
            line = line.strip()
            if line.isdigit():
                ids.append(line)
        # xdotool 在某些版本 --name '' 返回空；退回 search --all/--onlyvisible 全量。
        if not ids:
            cp = run_cmd(["xdotool", "search", flag, "--name", ".*"])
            ids = [ln.strip() for ln in cp.stdout.splitlines() if ln.strip().isdigit()]

        # 并发查询每个窗口，避免窗口多时串行过慢。
        with ThreadPoolExecutor(max_workers=8) as pool:
            results = list(pool.map(self._inspect, ids))

        windows = [w for w in results if w is not None]
        windows.sort(key=lambda w: (w.pid or 0, w.title))
        return windows

    def _inspect(self, wid: str) -> WindowInfo | None:
        try:
            cp = run_cmd(["xwininfo", "-id", wid, "-stats"], timeout=8)
            text = cp.stdout
            if cp.returncode != 0 or "xwininfo:" not in text:
                return None
            x = _grab_int(text, r"Absolute upper-left X:\s*(-?\d+)")
            y = _grab_int(text, r"Absolute upper-left Y:\s*(-?\d+)")
            w = _grab_int(text, r"Width:\s*(\d+)")
            h = _grab_int(text, r"Height:\s*(\d+)")
            if x is None or y is None or w is None or h is None:
                return None
            map_state = _grab_str(text, r"Map State:\s*(\S+)") or ""
            visible = map_state == "IsViewable"

            title = ""
            try:
                t = run_cmd(["xdotool", "getwindowname", wid], timeout=5)
                title = t.stdout.strip()
            except RuntimeError:
                pass

            pid: int | None = None
            try:
                p = run_cmd(["xdotool", "getwindowpid", wid], timeout=5)
                if p.stdout.strip().isdigit():
                    pid = int(p.stdout.strip())
            except RuntimeError:
                pass

            return WindowInfo(
                id=wid,
                title=title,
                rect=Rect(x, y, w, h),
                pid=pid,
                process_name=process_name(pid),
                visible=visible,
                extra={"map_state": map_state, "hex_id": hex(int(wid))},
            )
        except (RuntimeError, ValueError, OSError):
            return None

    # ---------- 屏幕 ----------
    def screen_info(self) -> ScreenInfo:
        cp = run_cmd(["xrandr", "--current"], timeout=8)
        text = cp.stdout
        m = re.search(r"current\s+(\d+)\s+x\s+(\d+)", text)
        if m:
            sw, sh = int(m.group(1)), int(m.group(2))
        else:
            # 退回根窗口尺寸
            root = run_cmd(["xwininfo", "-root"], timeout=8).stdout
            sw = _grab_int(root, r"Width:\s*(\d+)") or 1920
            sh = _grab_int(root, r"Height:\s*(\d+)") or 1080

        monitors: list[dict] = []
        for line in text.splitlines():
            mm = re.search(
                r"^(\S+)\s+connected(?:\s+primary)?\s+(\d+)x(\d+)\+(-?\d+)\+(-?\d+)",
                line,
            )
            if mm:
                monitors.append({
                    "name": mm.group(1),
                    "rect": Rect(int(mm.group(4)), int(mm.group(5)),
                                 int(mm.group(2)), int(mm.group(3))).to_dict(),
                    "primary": "primary" in line.split("connected", 1)[0] or " primary " in line,
                })
        return ScreenInfo(
            width=sw, height=sh,
            bounds=Rect(0, 0, sw, sh),
            monitors=monitors,
            scale_factor=1.0,
        )


def _grab_int(text: str, pattern: str) -> int | None:
    m = re.search(pattern, text)
    return int(m.group(1)) if m else None


def _grab_str(text: str, pattern: str) -> str | None:
    m = re.search(pattern, text)
    return m.group(1) if m else None
