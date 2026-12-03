"""通用工具：命令探测、进程名解析、输出路径、ffmpeg 封装辅助。"""
from __future__ import annotations

import os
import shutil
import subprocess
import sys
from typing import Optional


def which(name: str) -> Optional[str]:
    return shutil.which(name)


def run_cmd(argv: list[str], *, timeout: float = 15.0,
            check: bool = False) -> subprocess.CompletedProcess:
    """运行外部命令，返回 CompletedProcess；失败时统一抛 RuntimeError。"""
    try:
        cp = subprocess.run(
            argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, timeout=timeout,
        )
    except FileNotFoundError as exc:
        raise RuntimeError(f"命令不存在: {argv[0]}") from exc
    except subprocess.TimeoutExpired as exc:
        raise RuntimeError(f"命令超时: {' '.join(argv)}") from exc
    if check and cp.returncode != 0:
        raise RuntimeError(
            f"命令失败({cp.returncode}): {' '.join(argv)}\n{cp.stderr.strip()}"
        )
    return cp


def process_name(pid: Optional[int]) -> str:
    """跨平台读取进程名。"""
    if not pid:
        return ""
    # Linux
    if sys.platform.startswith("linux"):
        try:
            with open(f"/proc/{pid}/comm", "r", encoding="utf-8") as fh:
                return fh.read().strip()
        except OSError:
            pass
    # Windows / macOS：退而求其次用 ps
    try:
        cp = run_cmd(["ps", "-p", str(pid), "-o", "comm="], timeout=5)
        name = cp.stdout.strip().splitlines()
        if name:
            return os.path.basename(name[0])
    except RuntimeError:
        pass
    return ""


def ffmpeg_bin() -> str:
    path = which("ffmpeg")
    if not path:
        raise RuntimeError("未找到 ffmpeg，请把 ffmpeg 加入 PATH")
    return path


def ensure_parent(path: str) -> None:
    parent = os.path.dirname(os.path.abspath(path))
    if parent:
        os.makedirs(parent, exist_ok=True)


def human_size(n: int) -> str:
    for unit in ("B", "KB", "MB", "GB"):
        if n < 1024:
            return f"{n:.0f}{unit}"
        n /= 1024.0  # type: ignore[assignment]
    return f"{n:.1f}TB"


def default_output(ext: str) -> str:
    import datetime
    ts = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    return os.path.join(os.getcwd(), f"gxcap-{ts}.{ext}")
