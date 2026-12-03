#!/usr/bin/env bash
# 端到端验证：在无显示器的 Linux 上用 Xvfb 起虚拟屏 + xterm 测试窗口，
# 真实跑通窗口探测 / 截图 / 录视频 / GIF，并校验产物。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-/tmp/gxcap-e2e}"
DISP="${DISP:-:99}"
mkdir -p "$OUT"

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

xterm -geometry 80x24+120+80 -title "GXCAP-E2E" -e "sleep 60" >"$OUT/xterm.log" 2>&1 &
XTERM_PID=$!
sleep 2
xdotool search --onlyvisible --name GXCAP-E2E >/dev/null || { echo "测试窗口未出现"; exit 1; }

echo "== windows =="
python3 -m gxcap windows --json >"$OUT/windows.json"
python3 -c "import json;d=json.load(open('$OUT/windows.json'));assert any(w['title']=='GXCAP-E2E' for w in d);print('窗口探测 OK, 共',len(d),'个')"

echo "== locate =="
python3 -m gxcap locate --window GXCAP-E2E --json >"$OUT/locate.json"
python3 -c "
import json;d=json.load(open('$OUT/locate.json'))
assert d['rect']['w']>0 and d['rect']['h']>0 and d['pid']
print('定位 OK:', d['rect'])"

echo "== shot x4 =="
python3 -m gxcap shot -o "$OUT/full.png" >/dev/null
python3 -m gxcap shot --window GXCAP-E2E -o "$OUT/win.png" >/dev/null
python3 -m gxcap shot --rect 120,80,200,100 -o "$OUT/area.png" >/dev/null
python3 -m gxcap shot --window GXCAP-E2E --rel 0,0,200,100 -o "$OUT/rel.png" >/dev/null
python3 -c "
from PIL import Image
assert Image.open('$OUT/full.png').size==(1280,720)
assert Image.open('$OUT/win.png').size[0]>0
assert Image.open('$OUT/area.png').size==(200,100)
assert Image.open('$OUT/rel.png').size==(200,100)
print('截图 OK')"

echo "== record =="
python3 -m gxcap record --window GXCAP-E2E --duration 2 --fps 15 -o "$OUT/demo.mp4" >/dev/null
ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,nb_frames -of csv=p=0 "$OUT/demo.mp4"

echo "== gif =="
python3 -m gxcap gif --window GXCAP-E2E --duration 2 --fps 10 --width 400 -o "$OUT/demo.gif" >/dev/null
python3 -c "
from PIL import Image
im=Image.open('$OUT/demo.gif');assert im.n_frames>=5;print('GIF OK:',im.size,im.n_frames,'帧')"

echo "全部端到端验证通过。产物在 $OUT"
