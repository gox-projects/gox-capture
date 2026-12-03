#!/usr/bin/env bash
# Rust 版端到端验证：Xvfb 虚拟屏 + xterm 测试窗口，跑通全功能。
# 用法：bash rust/tests/e2e.sh [输出目录]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-/tmp/gxcap-rust-e2e}"
DISP="${DISP:-:99}"
mkdir -p "$OUT"

# 确保 release 已编译
[ -x "$ROOT/target/release/gxcap" ] || (cd "$ROOT" && cargo build --release --offline)
GXCAP="$ROOT/target/release/gxcap"

cleanup() {
  [ -n "${XTERM_PID:-}" ] && kill "$XTERM_PID" 2>/dev/null || true
  [ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true
  pkill -f "Xvfb $DISP" 2>/dev/null || true
}
trap cleanup EXIT

Xvfb "$DISP" -screen 0 1280x720x24 -nolisten tcp >"$OUT/xvfb.log" 2>&1 &
XVFB_PID=$!
sleep 2
export DISPLAY="$DISP"
xdpyinfo >/dev/null 2>&1 || { echo "Xvfb 启动失败"; cat "$OUT/xvfb.log"; exit 1; }

xterm -geometry 80x24+120+80 -title "GXCAP-RUST-E2E" -e "sleep 60" >"$OUT/xterm.log" 2>&1 &
XTERM_PID=$!
sleep 2
xdotool search --onlyvisible --name GXCAP-RUST-E2E >/dev/null || { echo "测试窗口未出现"; exit 1; }

echo "== unit tests =="
(cd "$ROOT" && cargo test --offline -q)

echo "== windows =="
$GXCAP windows --json >"$OUT/windows.json"
python3 -c "import json;d=json.load(open('$OUT/windows.json'));assert any(w['title']=='GXCAP-RUST-E2E' for w in d);print('窗口探测 OK, 共',len(d),'个')"

echo "== locate =="
$GXCAP locate --window GXCAP-RUST-E2E --json >"$OUT/locate.json"
python3 -c "
import json;d=json.load(open('$OUT/locate.json'))
assert d['rect']=={'x':120,'y':80,'w':484,'h':316}, d['rect']
assert d['pid'] and d['process_name']=='xterm'
print('定位 OK:', d['rect'])"

echo "== shot x4 =="
$GXCAP shot -o "$OUT/full.png" >/dev/null
$GXCAP shot --window GXCAP-RUST-E2E -o "$OUT/win.png" >/dev/null
$GXCAP shot --rect 120,80,200,100 -o "$OUT/area.png" >/dev/null
$GXCAP shot --window GXCAP-RUST-E2E --rel 0,0,200,100 -o "$OUT/rel.png" >/dev/null
python3 -c "
from PIL import Image
assert Image.open('$OUT/full.png').size==(1280,720)
assert Image.open('$OUT/win.png').size==(484,316)
assert Image.open('$OUT/area.png').size==(200,100)
assert Image.open('$OUT/rel.png').size==(200,100)
print('截图 OK')"

echo "== record =="
$GXCAP record --window GXCAP-RUST-E2E --duration 2 --fps 15 -o "$OUT/demo.mp4" >/dev/null
ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,nb_frames -of csv=p=0 "$OUT/demo.mp4"

echo "== gif =="
$GXCAP gif --window GXCAP-RUST-E2E --duration 2 --fps 10 --width 400 -o "$OUT/demo.gif" >/dev/null
python3 -c "
from PIL import Image
im=Image.open('$OUT/demo.gif');assert im.n_frames>=5;print('GIF OK:',im.size,im.n_frames,'帧')"

echo "全部端到端验证通过（Rust）。产物在 $OUT"
