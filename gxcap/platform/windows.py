"""Windows 窗口后端：ctypes 调 user32/kernel32，零第三方依赖。

覆盖：EnumWindows 枚举、GetWindowText、GetWindowRect、GetWindowThreadProcessId、
QueryFullProcessImageName 取进程名、GetSystemMetrics 取屏幕。
DPI：SetProcessDpiAwarenessContext / SetProcessDPIAware 让本进程 DPI-Aware，
避免 GetWindowRect 在 125%/150% 缩放下拿到虚拟化坐标。
"""
from __future__ import annotations

import ctypes
from ctypes import wintypes

from ..models import Rect, ScreenInfo, WindowInfo
from . import WindowBackend

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

# 让进程 DPI-Aware（Win10 1703+），失败则退回旧 API。
try:
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))  # PER_MONITOR_AWARE_V2
except Exception:  # noqa: BLE001
    try:
        user32.SetProcessDPIAware()
    except Exception:  # noqa: BLE001
        pass


class RECT(ctypes.Structure):
    _fields_ = [
        ("left", wintypes.LONG),
        ("top", wintypes.LONG),
        ("right", wintypes.LONG),
        ("bottom", wintypes.LONG),
    ]


WNDENUMPROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.IsWindowVisible.restype = wintypes.BOOL
user32.GetWindowTextLengthW.argtypes = [wintypes.HWND]
user32.GetWindowTextLengthW.restype = ctypes.c_int
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetWindowTextW.restype = ctypes.c_int
user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(RECT)]
user32.GetWindowRect.restype = wintypes.BOOL
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user32.GetWindowThreadProcessId.restype = wintypes.DWORD
user32.GetSystemMetrics.argtypes = [ctypes.c_int]
user32.GetSystemMetrics.restype = ctypes.c_int
user32.EnumWindows.argtypes = [WNDENUMPROC, wintypes.LPARAM]
user32.EnumWindows.restype = wintypes.BOOL

kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
kernel32.OpenProcess.restype = wintypes.HANDLE
kernel32.QueryFullProcessImageNameW.argtypes = [
    wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)
]
kernel32.QueryFullProcessImageNameW.restype = wintypes.BOOL
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
kernel32.CloseHandle.restype = wintypes.BOOL

PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
SM_XVIRTUALSCREEN = 76
SM_YVIRTUALSCREEN = 77
SM_CXVIRTUALSCREEN = 78
SM_CYVIRTUALSCREEN = 79
SM_CMONITORS = 80


def _window_title(hwnd: wintypes.HWND) -> str:
    length = user32.GetWindowTextLengthW(hwnd)
    if length <= 0:
        return ""
    buf = ctypes.create_unicode_buffer(length + 1)
    user32.GetWindowTextW(hwnd, buf, length + 1)
    return buf.value


def _window_pid(hwnd: wintypes.HWND) -> int | None:
    pid = wintypes.DWORD()
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    return pid.value or None


def _pid_process_name(pid: int | None) -> str:
    if not pid:
        return ""
    handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not handle:
        return ""
    try:
        size = wintypes.DWORD(32768)
        buf = ctypes.create_unicode_buffer(size.value)
        if kernel32.QueryFullProcessImageNameW(handle, 0, buf, ctypes.byref(size)):
            import os
            return os.path.basename(buf.value)
    finally:
        kernel32.CloseHandle(handle)
    return ""


class WindowsBackend(WindowBackend):
    name = "windows"

    def is_available(self) -> bool:
        return True  # 本模块只在 win32 导入成功

    def capabilities(self) -> dict:
        cap = super().capabilities()
        cap.update({"dpi_aware": True, "gdigrab": True})
        return cap

    def list_windows(self, *, include_invisible: bool = False) -> list[WindowInfo]:
        windows: list[WindowInfo] = []

        @WNDENUMPROC
        def callback(hwnd: wintypes.HWND, _lparam: wintypes.LPARAM) -> wintypes.BOOL:
            visible = bool(user32.IsWindowVisible(hwnd))
            if not visible and not include_invisible:
                return True
            title = _window_title(hwnd)
            rect = RECT()
            if not user32.GetWindowRect(hwnd, ctypes.byref(rect)):
                return True
            w = rect.right - rect.left
            h = rect.bottom - rect.top
            if w <= 0 or h <= 0:
                return True
            pid = _window_pid(hwnd)
            windows.append(WindowInfo(
                id=str(int(hwnd)), title=title,
                rect=Rect(rect.left, rect.top, w, h),
                pid=pid, process_name=_pid_process_name(pid),
                visible=visible,
                extra={"hwnd": int(hwnd)},
            ))
            return True

        user32.EnumWindows(callback, 0)
        windows.sort(key=lambda w: (w.pid or 0, w.title))
        return windows

    def screen_info(self) -> ScreenInfo:
        vx = user32.GetSystemMetrics(SM_XVIRTUALSCREEN)
        vy = user32.GetSystemMetrics(SM_YVIRTUALSCREEN)
        vw = user32.GetSystemMetrics(SM_CXVIRTUALSCREEN)
        vh = user32.GetSystemMetrics(SM_CYVIRTUALSCREEN)
        count = user32.GetSystemMetrics(SM_CMONITORS)
        return ScreenInfo(
            width=vw, height=vh, bounds=Rect(vx, vy, vw, vh),
            monitors=[{"index": i} for i in range(count)],
            scale_factor=1.0,  # 已 DPI-Aware，坐标为物理像素
        )
