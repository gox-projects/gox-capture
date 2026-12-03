#!/usr/bin/env python3
"""gxcap 可执行入口（可直接运行，也可 pip 安装后用 gxcap 命令）。"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))

from gxcap.cli import main  # noqa: E402

if __name__ == "__main__":
    raise SystemExit(main())
