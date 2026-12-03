"""gxcap 命令行入口。

子命令：
  windows   列出桌面窗口（位置/尺寸/标题/PID/进程名）
  locate    定位一个窗口，输出其位置信息（JSON 友好）
  shot      截图（全屏 / 窗口 / 坐标区域 / 窗口内相对区域）
  record    录制视频（mp4）
  gif       录制 GIF
  info      环境与能力探测

坐标与窗口选择（shot/record/gif 共用）：
  --window NAME   按标题/进程名子串选窗口
  --pid N         按 PID 选窗口
  --id ID         按窗口 ID 选窗口
  --rect X,Y,W,H  屏幕绝对坐标区域
  --rel X,Y,W,H   相对所选窗口左上角的区域（需配合 --window/--pid/--id）
  三者都不给      全屏

所有命令可用 --json 输出结构化结果。
"""
from __future__ import annotations

import argparse
import json
import os
import sys
from typing import Optional

from . import __version__
from .models import parse_rect_arg
from .platform import detect_backend
from .screen import (ShotResult, resolve_target_rect, resolve_window, screenshot)
from .recorder import RecordResult, build_capture_spec, record_gif, record_video
from .util import default_output, ffmpeg_bin, human_size, which


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="gxcap",
        description="跨平台桌面窗口探测 / 截图 / 录屏 / GIF 工具",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="示例:\n"
               "  gxcap windows --json\n"
               "  gxcap locate --window desktop-demo\n"
               "  gxcap shot --window Chrome -o shot.png\n"
               "  gxcap shot --rect 100,100,800,600 -o area.png\n"
               "  gxcap shot --window Chrome --rel 0,0,400,300 -o half.png\n"
               "  gxcap record --rect 0,0,1280,720 --duration 8 -o demo.mp4\n"
               "  gxcap gif --window Notepad --duration 3 --width 640 -o demo.gif\n",
    )
    p.add_argument("--version", action="version", version=f"%(prog)s {__version__}")
    sub = p.add_subparsers(dest="cmd", required=True)

    # windows
    pw = sub.add_parser("windows", help="列出桌面窗口")
    _add_common(pw)
    pw.add_argument("--include-invisible", action="store_true", help="包含不可见窗口")
    pw.add_argument("--name", default="", help="按标题/进程名子串过滤")

    # locate
    pl = sub.add_parser("locate", help="定位一个窗口并输出位置信息")
    _add_selector(pl)
    _add_common(pl)

    # shot / record / gif：共享目标选择参数
    for name, help_text in (
        ("shot", "截图（全屏/窗口/坐标区域）"),
        ("record", "录制视频（mp4）"),
        ("gif", "录制 GIF"),
    ):
        pc = sub.add_parser(name, help=help_text)
        _add_selector(pc)
        _add_target(pc)
        pc.add_argument("-o", "--output", default="", help="输出文件路径")
        pc.add_argument("--no-mouse", action="store_true", help="录制时不显示鼠标")
        if name == "shot":
            pc.add_argument("--format", choices=["png", "jpg"], default="png", help="图片格式")
        else:
            pc.add_argument("--duration", type=float, default=(5.0 if name == "record" else 3.0),
                            help="录制时长（秒）")
            pc.add_argument("--fps", type=int, default=(30 if name == "record" else 15),
                            help="帧率")
            pc.add_argument("--width", type=int, default=0,
                            help="GIF 缩放宽度（等比），0 表示不缩放（仅 gif）")
        _add_common(pc)

    # info
    pi = sub.add_parser("info", help="环境与能力探测")
    _add_common(pi)
    return p


def _add_common(p: argparse.ArgumentParser) -> None:
    p.add_argument("--json", action="store_true", help="输出 JSON")


def _add_selector(p: argparse.ArgumentParser) -> None:
    p.add_argument("--window", default="", help="按标题/进程名子串选窗口")
    p.add_argument("--pid", type=int, default=None, help="按 PID 选窗口")
    p.add_argument("--id", dest="wid", default="", help="按窗口 ID 选窗口")


def _add_target(p: argparse.ArgumentParser) -> None:
    p.add_argument("--rect", default="", help="屏幕绝对坐标 X,Y,W,H")
    p.add_argument("--rel", default="", help="相对所选窗口左上角 X,Y,W,H")


def _emit(obj, as_json: bool, text_fn) -> None:
    if as_json:
        if hasattr(obj, "to_dict"):
            data = obj.to_dict()
        elif isinstance(obj, list):
            data = [o.to_dict() if hasattr(o, "to_dict") else o for o in obj]
        else:
            data = obj
        print(json.dumps(data, ensure_ascii=False, indent=2))
    else:
        print(text_fn())


def _parse_target(args) -> tuple[Optional[object], Optional[object]]:
    rect = parse_rect_arg(args.rect) if getattr(args, "rect", "") else None
    rel = parse_rect_arg(args.rel) if getattr(args, "rel", "") else None
    return rect, rel


def cmd_windows(args, backend) -> int:
    wins = backend.list_windows(include_invisible=args.include_invisible)
    if args.name:
        wins = [w for w in wins if w.matches(name=args.name)]
    def text():
        if not wins:
            return "（没有匹配窗口）"
        lines = [f"{'ID':<12} {'PID':<8} {'进程':<20} {'位置/尺寸':<22} 标题"]
        for w in wins:
            lines.append(
                f"{w.id[:12]:<12} {str(w.pid or '-'):<8} {w.process_name[:20]:<20} "
                f"{str(w.rect):<22} {w.title}"
            )
        return "\n".join(lines)
    _emit(wins, args.json, text)
    return 0


def cmd_locate(args, backend) -> int:
    w = resolve_window(backend, name=args.window, pid=args.pid, wid=args.wid)
    def text():
        return (
            f"窗口 ID : {w.id}\n"
            f"标题    : {w.title}\n"
            f"进程    : {w.process_name} (PID {w.pid or '-'})\n"
            f"位置    : ({w.rect.x}, {w.rect.y})\n"
            f"尺寸    : {w.rect.w} x {w.rect.h}\n"
            f"矩形    : {w.rect}\n"
            f"可见    : {w.visible}"
        )
    _emit(w, args.json, text)
    return 0


def _resolve(args, backend):
    rect, rel = _parse_target(args)
    return resolve_target_rect(
        backend, name=args.window, pid=args.pid, wid=args.wid,
        rect=rect, rel=rel,
    )


def cmd_shot(args, backend) -> int:
    target_rect, source, _win = _resolve(args, backend)
    out = args.output or default_output(args.format)
    if args.format == "jpg" and not out.lower().endswith((".jpg", ".jpeg")):
        out += ".jpg"
    result: ShotResult = screenshot(target_rect, out, source=source)
    def text():
        return (f"已截图: {result.path}\n"
                f"区域: {result.rect}  尺寸: {result.width}x{result.height}  "
                f"大小: {human_size(result.bytes)}  来源: {source}")
    _emit(result, args.json, text)
    return 0


def cmd_record(args, backend) -> int:
    target_rect, source, _win = _resolve(args, backend)
    out = args.output or default_output("mp4")
    result: RecordResult = record_video(
        target_rect, out, duration=args.duration, fps=args.fps,
        show_mouse=not args.no_mouse, source=source,
    )
    def text():
        return (f"已录制: {result.path}\n"
                f"区域: {result.rect}  时长: {result.duration}s  {result.fps}fps  "
                f"大小: {human_size(result.bytes)}")
    _emit(result, args.json, text)
    return 0


def cmd_gif(args, backend) -> int:
    target_rect, source, _win = _resolve(args, backend)
    out = args.output or default_output("gif")
    result: RecordResult = record_gif(
        target_rect, out, duration=args.duration, fps=args.fps,
        width=args.width, show_mouse=not args.no_mouse, source=source,
    )
    def text():
        return (f"已录制 GIF: {result.path}\n"
                f"区域: {result.rect}  时长: {result.duration}s  {result.fps}fps  "
                f"大小: {human_size(result.bytes)}")
    _emit(result, args.json, text)
    return 0


def cmd_info(args, backend) -> int:
    info = {
        "version": __version__,
        "platform": sys.platform,
        "python": sys.version.split()[0],
        "backend": backend.capabilities(),
        "tools": {
            "ffmpeg": which("ffmpeg"),
            "ffprobe": which("ffprobe"),
            "scrot": which("scrot"),
            "import": which("import"),
        },
    }
    try:
        info["screen"] = backend.screen_info().to_dict()
    except Exception as exc:  # noqa: BLE001
        info["screen_error"] = str(exc)
    def text():
        lines = [f"gxcap {__version__}  platform={sys.platform}  python={info['python']}",
                 f"后端: {info['backend']}",
                 f"工具: ffmpeg={info['tools']['ffmpeg']}  ffprobe={info['tools']['ffprobe']}"]
        if "screen" in info:
            lines.append(f"屏幕: {info['screen']['width']}x{info['screen']['height']}  "
                         f"显示器 {len(info['screen']['monitors'])}")
        return "\n".join(lines)
    _emit(info, args.json, text)
    return 0


def main(argv: Optional[list[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        backend = detect_backend()
        handlers = {
            "windows": cmd_windows, "locate": cmd_locate,
            "shot": cmd_shot, "record": cmd_record,
            "gif": cmd_gif, "info": cmd_info,
        }
        return handlers[args.cmd](args, backend)
    except Exception as exc:  # noqa: BLE001
        if getattr(args, "json", False):
            print(json.dumps({"error": str(exc)}, ensure_ascii=False))
        else:
            print(f"error: {exc}", file=sys.stderr)
        return 1
