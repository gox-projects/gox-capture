# gxcap — 桌面窗口探测 / 截图 / 录屏 / GIF 工具

一个跨平台命令行工具，用来**探测当前运行的 APP 在桌面上的位置**，并对**全屏 / 指定窗口 / 指定坐标区域**截图、录视频、录 GIF。所有结果支持 JSON 输出，方便脚本与 AI 消费。

> 与 `gox-probe` 的分工：`gox-probe` 是**进程内**渲染 GX 场景树的探针（读节点树、像素、断言）；`gxcap` 是**操作系统桌面层**工具（探测真实窗口、抓真实屏幕）。两者互补，不重复。

## 能力

| 能力 | 命令 | 说明 |
|---|---|---|
| 窗口探测 | `gxcap windows` | 列出所有可见窗口：ID / PID / 进程名 / 坐标 / 尺寸 / 标题 |
| 定位窗口 | `gxcap locate` | 按名称/PID/ID 定位一个窗口，输出其位置信息 |
| 截图 | `gxcap shot` | 全屏 / 指定窗口 / 屏幕坐标区域 / 窗口内相对区域 |
| 录视频 | `gxcap record` | 录制区域为 mp4（H.264 优先，无则 mpeg4） |
| 录 GIF | `gxcap gif` | 录制区域为 GIF（两段式 palette，色彩更准） |
| 环境探测 | `gxcap info` | 后端能力、ffmpeg、屏幕信息 |

## 安装

需要 Python 3.9+ 和 ffmpeg（视频/GIF 必需）。

```bash
pip install -e .          # 之后可直接用 gxcap 命令
# 或不安装，直接：python3 -m gxcap <命令>
```

平台依赖：

| 平台 | 窗口探测依赖 | 截图/录制依赖 |
|---|---|---|
| Linux | `xdotool` `xwininfo` `xrandr` | `ffmpeg`（x11grab）；截图回退需要 X11 版 Pillow |
| Windows | 无（ctypes/user32） | `ffmpeg`（gdigrab） |
| macOS | 无（ctypes/CoreGraphics） | `ffmpeg`（avfoundation）、`screencapture` |

```bash
# Debian/Ubuntu
sudo apt install ffmpeg xdotool x11-utils xrandr
```

无显示器环境（CI/服务器）可用 `Xvfb` 起虚拟屏后正常运行：
```bash
Xvfb :99 -screen 0 1280x720x24 & DISPLAY=:99 gxcap shot -o shot.png
```

## 用法

```bash
# 列出窗口（表格 / JSON）
gxcap windows
gxcap windows --json

# 定位某个 APP 的窗口（名称子串，大小写不敏感；可 --pid / --id）
gxcap locate --window desktop-demo
gxcap locate --window chrome --json

# 截图
gxcap shot -o full.png                            # 全屏
gxcap shot --window "Untitled - Notepad" -o w.png # 指定窗口
gxcap shot --rect 100,100,800,600 -o area.png     # 屏幕绝对坐标区域
gxcap shot --window chrome --rel 0,0,400,300 -o half.png  # 窗口内相对区域

# 录视频
gxcap record --rect 0,0,1280,720 --duration 8 --fps 30 -o demo.mp4
gxcap record --window desktop-demo --duration 5 -o app.mp4

# 录 GIF
gxcap gif --window Notepad --duration 3 --fps 15 --width 640 -o demo.gif
gxcap gif --rect 200,150,600,400 --duration 4 -o area.gif
```

### 坐标语义

- **绝对坐标** `--rect X,Y,W,H`：以虚拟桌面左上角为原点（多屏可含负坐标）。
- **窗口** `--window / --pid / --id`：自动定位目标窗口矩形（多匹配时取面积最大者）。
- **相对坐标** `--rel X,Y,W,H`：相对所选窗口左上角，需配合窗口选择器。
- 三者都不给 → 全屏。

## 开发

```bash
python3 -m unittest discover -s tests -v
```
