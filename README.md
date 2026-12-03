# gxcap — 桌面窗口探测 / 截图 / 录屏 / GIF 工具

一个跨平台命令行工具，用来**探测当前运行的 APP 在桌面上的位置**，并对**全屏 / 指定窗口 / 指定坐标区域**截图、录视频、录 GIF。所有结果支持 JSON 输出，方便脚本与 AI 消费。

> 与 `gox-probe` 的分工：`gox-probe` 是**进程内**渲染 GX 场景树的探针（读节点树、像素、断言）；`gxcap` 是**操作系统桌面层**工具（探测真实窗口、抓真实屏幕）。两者互补，不重复。

## 两套实现

本仓库有两套实现，命令接口、JSON 输出、坐标语义完全一致：

| 实现 | 目录 | 状态 | 特点 |
|---|---|---|---|
| **Rust（主推）** | `rust/` | ✅ 生产版本 | 单文件二进制 ~665KB、零运行时依赖、窗口探测直连 X server |
| Python（参考） | `gxcap/` | ✅ 保留 | 开发原型，ctypes + 外部命令 |

**为什么主推 Rust**：窗口探测从"fork 一堆 `xdotool`/`xwininfo`"改成 x11rb 直连 X server 批量查询。实测 10 次窗口探测：

| 实现 | 平均耗时 |
|---|---|
| Python（fork 外部命令） | ~73.8 ms |
| **Rust（x11rb 直连）** | **~2.3 ms（约 32×）** |

而且 Rust 版是单个静态二进制，用户无需安装 Python/Pillow，与 GoX 的 Rust 后端共用工具链。

## 能力

| 能力 | 命令 | 说明 |
|---|---|---|
| 窗口探测 | `gxcap windows` | 列出所有可见窗口：ID / PID / 进程名 / 坐标 / 尺寸 / 标题 |
| 定位窗口 | `gxcap locate` | 按名称/PID/ID 定位一个窗口，输出其位置信息 |
| 截图 | `gxcap shot` | 全屏 / 指定窗口 / 屏幕坐标区域 / 窗口内相对区域 |
| 录视频 | `gxcap record` | 录制区域为 mp4（H.264 优先，无则 mpeg4） |
| 录 GIF | `gxcap gif` | 录制区域为 GIF（两段式 palette，色彩更准） |
| 环境探测 | `gxcap info` | 后端能力、ffmpeg、屏幕信息 |

## 安装（Rust 版）

需要 Rust 1.70+ 和 ffmpeg（视频/GIF 必需）。

```bash
cd rust
cargo build --release           # 产物：rust/target/release/gxcap（单文件 ~665KB）
cp target/release/gxcap /usr/local/bin/   # 可选：装到 PATH
```

Windows/macOS 交叉编译或本机编译均支持（平台后端用原生 FFI，无第三方平台库）。

平台依赖：

| 平台 | 窗口探测 | 截图/录制依赖 |
|---|---|---|
| Linux | x11rb 直连 X server（无需 xdotool） | ffmpeg x11grab |
| Windows | Win32 FFI（user32，含 DPI-Aware） | ffmpeg gdigrab |
| macOS | CoreGraphics FFI | ffmpeg avfoundation + screencapture |

```bash
# Debian/Ubuntu（只需 ffmpeg；窗口探测不需要 xdotool）
sudo apt install ffmpeg
```

无显示器环境（CI/服务器）用 Xvfb 起虚拟屏即可：
```bash
Xvfb :99 -screen 0 1280x720x24 & DISPLAY=:99 gxcap shot -o shot.png
```

<details>
<summary>Python 参考版安装（可选）</summary>

需要 Python 3.9+ 和 ffmpeg：
```bash
pip install -e .          # 之后可直接用 gxcap 命令
# 或不安装：python3 -m gxcap <命令>
```
Linux Python 版额外需要 `xdotool x11-utils xrandr`（探测走外部命令）。

</details>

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

## 验证

```bash
# Rust 版：单元测试 + Xvfb 端到端
cd rust && cargo test --offline && bash tests/e2e.sh
# Python 版：单元测试 + Xvfb 端到端
python3 -m unittest discover -s tests -v && bash tests/e2e_xvfb.sh
```

端到端脚本会在 Xvfb 虚拟屏起真实 xterm 窗口，跑通窗口探测 → 定位 → 4 种截图 → 录视频 → 录 GIF，并校验产物（尺寸、帧数、编码）。两版探测结果已对齐（同一窗口均报 `120,80 484x316`）。
