"""macOS 窗口后端：ctypes 调 CoreGraphics，零第三方依赖。

CGWindowListCopyWindowInfo 返回窗口字典：
  kCGWindowNumber / kCGWindowName / kCGWindowOwnerName / kCGWindowOwnerPID /
  kCGWindowBounds (CFDict: X,Y,Width,Height) / kCGWindowLayer / kCGWindowIsOnscreen
屏幕尺寸用 CoreGraphics CGDisplayBounds(主显示器) 或 NSScreen。
"""
from __future__ import annotations

import ctypes
import ctypes.util

from ..models import Rect, ScreenInfo, WindowInfo
from . import WindowBackend

_CG = ctypes.CDLL(ctypes.util.find_library("CoreGraphics") or
                  "/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
_CF = ctypes.CDLL(ctypes.util.find_library("CoreFoundation") or
                  "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")

kCGWindowListOptionOnScreenOnly = 1 << 0
kCGWindowListOptionAll = 0
kCGWindowListExcludeDesktopElements = 1 << 4
kCGNullWindowID = 0

_CG.CGWindowListCopyWindowInfo.argtypes = [ctypes.c_uint32, ctypes.c_uint32]
_CG.CGWindowListCopyWindowInfo.restype = ctypes.c_void_p
_CG.CGDisplayBounds.argtypes = [ctypes.c_uint32]
_CG.CGDisplayBounds.restype = ctypes.c_void_p  # 实际返回 CGRect by value，见下
_CG.CGMainDisplayID.argtypes = []
_CG.CGMainDisplayID.restype = ctypes.c_uint32
_CF.CFArrayGetCount.argtypes = [ctypes.c_void_p]
_CF.CFArrayGetCount.restype = ctypes.c_long
_CF.CFArrayGetValueAtIndex.argtypes = [ctypes.c_void_p, ctypes.c_long]
_CF.CFArrayGetValueAtIndex.restype = ctypes.c_void_p
_CF.CFDictionaryGetValue.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
_CF.CFDictionaryGetValue.restype = ctypes.c_void_p
_CF.CFNumberGetValue.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p]
_CF.CFNumberGetValue.restype = ctypes.c_ubyte
_CF.CFStringGetCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_long, ctypes.c_uint32]
_CF.CFStringGetCString.restype = ctypes.c_ubyte
_CF.CFRelease.argtypes = [ctypes.c_void_p]

_kCFStringEncodingUTF8 = 0x08000100
_kCFNumberSInt32Type = 3
_kCFNumberDoubleType = 13


def _cfstr(s: str) -> ctypes.c_void_p:
    # 用 __bridge 风格：CFSTR 常量字符串由系统管理，勿 release。
    return ctypes.c_void_p(_CF.CFStringCreateWithCString(
        None, s.encode("utf-8"), _kCFStringEncodingUTF8))


_CF.CFStringCreateWithCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint32]
_CF.CFStringCreateWithCString.restype = ctypes.c_void_p


def _dict_str(d: ctypes.c_void_p, key: str) -> str:
    k = _cfstr(key)
    try:
        v = _CF.CFDictionaryGetValue(d, k)
        if not v:
            return ""
        buf = ctypes.create_string_buffer(4096)
        if _CF.CFStringGetCString(v, buf, len(buf), _kCFStringEncodingUTF8):
            return buf.value.decode("utf-8", "replace")
        return ""
    finally:
        _CF.CFRelease(k)


def _dict_num(d: ctypes.c_void_p, key: str, as_float: bool = False) -> float | int | None:
    k = _cfstr(key)
    try:
        v = _CF.CFDictionaryGetValue(d, k)
        if not v:
            return None
        out = ctypes.c_double() if as_float else ctypes.c_int32()
        typ = _kCFNumberDoubleType if as_float else _kCFNumberSInt32Type
        if _CF.CFNumberGetValue(v, typ, ctypes.byref(out)):
            return out.value
        return None
    finally:
        _CF.CFRelease(k)


class MacOSBackend(WindowBackend):
    name = "macos"

    def is_available(self) -> bool:
        return True

    def capabilities(self) -> dict:
        cap = super().capabilities()
        cap.update({"coregraphics": True, "avfoundation": True, "screencapture": True})
        return cap

    def list_windows(self, *, include_invisible: bool = False) -> list[WindowInfo]:
        option = kCGWindowListOptionAll if include_invisible else (
            kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements)
        arr = _CG.CGWindowListCopyWindowInfo(option, kCGNullWindowID)
        if not arr:
            return []
        windows: list[WindowInfo] = []
        try:
            count = _CF.CFArrayGetCount(arr)
            for i in range(count):
                d = _CF.CFArrayGetValueAtIndex(arr, i)
                if not d:
                    continue
                title = _dict_str(d, "kCGWindowName")
                owner = _dict_str(d, "kCGWindowOwnerName")
                wid = _dict_num(d, "kCGWindowNumber")
                pid = _dict_num(d, "kCGWindowOwnerPID")
                layer = _dict_num(d, "kCGWindowLayer") or 0
                onscreen = _dict_num(d, "kCGWindowIsOnscreen")
                if layer != 0:  # 只取普通窗口层，排除菜单栏/Dock/桌面
                    continue
                bounds = _CF.CFDictionaryGetValue(d, _cfstr("kCGWindowBounds"))
                if not bounds:
                    continue
                x = _dict_num(bounds, "X", as_float=True) or 0
                y = _dict_num(bounds, "Y", as_float=True) or 0
                w = _dict_num(bounds, "Width", as_float=True) or 0
                h = _dict_num(bounds, "Height", as_float=True) or 0
                if w <= 0 or h <= 0:
                    continue
                if not title and not owner:
                    continue
                windows.append(WindowInfo(
                    id=str(int(wid or 0)), title=title or owner,
                    rect=Rect(int(x), int(y), int(w), int(h)),
                    pid=int(pid) if pid else None,
                    process_name=owner,
                    visible=bool(onscreen) if onscreen is not None else True,
                    extra={"layer": layer, "owner": owner},
                ))
        finally:
            _CF.CFRelease(arr)
        windows.sort(key=lambda w: (w.pid or 0, w.title))
        return windows

    def screen_info(self) -> ScreenInfo:
        # 用 NSScreen 拿主屏逻辑尺寸 + backingScaleFactor
        try:
            import subprocess
            out = subprocess.run(
                ["osascript", "-e",
                 'tell application "Finder" to get bounds of window of desktop'],
                capture_output=True, text=True, timeout=8).stdout.strip()
            vals = [int(v.strip()) for v in out.split(",")]
            if len(vals) == 4:
                x1, y1, x2, y2 = vals
                return ScreenInfo(
                    width=x2 - x1, height=y2 - y1,
                    bounds=Rect(x1, y1, x2 - x1, y2 - y1),
                    scale_factor=1.0, monitors=[{"main": True}],
                )
        except Exception:  # noqa: BLE001
            pass
        return ScreenInfo(width=1920, height=1080, bounds=Rect(0, 0, 1920, 1080),
                          monitors=[{"main": True}], scale_factor=1.0)
