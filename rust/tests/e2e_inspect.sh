#!/usr/bin/env bash
# gxinspect 端到端验证：启动本地服务 + 用浏览器验证元素树/属性/高亮/拾取。
# 用法：bash rust/tests/e2e_inspect.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$ROOT/target/debug/gxinspect"
PORT="${PORT:-4778}"

[ -x "$BIN" ] || (cd "$ROOT" && cargo build --bin gxinspect --offline)

"$BIN" "$ROOT/tests/sample-snapshot.json" --no-open --port "$PORT" >/tmp/gxinspect-e2e.log 2>&1 &
SRV_PID=$!
trap 'kill $SRV_PID 2>/dev/null || true' EXIT
sleep 2

curl -sf "http://127.0.0.1:$PORT/health" >/dev/null || { echo "服务未启动"; cat /tmp/gxinspect-e2e.log; exit 1; }
PAGE=$(curl -s "http://127.0.0.1:$PORT/")
echo "$PAGE" | grep -q "const DOC = {" || { echo "DOC 未注入"; exit 1; }
echo "$PAGE" | grep -q "const IMG_DATA = \"data:image/png;base64," || { echo "截图未内嵌"; exit 1; }
echo "服务 + 数据注入 OK"

python3 - "$PORT" <<'PY'
import sys
from playwright.sync_api import sync_playwright
port = sys.argv[1]
with sync_playwright() as p:
    browser = p.chromium.launch(headless=True, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width":1440,"height":900})
    errs=[]; page.on("pageerror", lambda e: errs.append(str(e)))
    page.goto(f"http://127.0.0.1:{port}/", wait_until="networkidle")
    assert page.locator(".row").count()==6, "元素树节点数"
    page.locator('.tab[data-t="shot"]').click(); page.wait_for_timeout(200)
    assert page.locator("#shot-img").is_visible(), "截图可见"
    page.locator('.row[data-index="2"]').click(); page.wait_for_timeout(150)
    lbl = page.locator(".hl .lbl").inner_text()
    assert "buyBtn" in lbl, lbl
    page.locator("#pick-btn").click()
    box = page.locator("#shot-img").bounding_box(); s = box["width"]/800
    page.mouse.click(box["x"]+96*s, box["y"]+88*s); page.wait_for_timeout(150)
    assert "buyBtn" in page.locator(".row.sel").inner_text(), "拾取选中"
    page.locator("#search").fill("footer"); page.wait_for_timeout(100)
    assert page.locator(".row:not(.hidden)").count()>=1, "搜索"
    assert not errs, errs
    print("浏览器交互（树/属性/高亮/拾取/搜索）OK")
    browser.close()
PY

echo "gxinspect 端到端验证通过"
