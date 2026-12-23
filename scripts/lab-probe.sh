#!/usr/bin/env bash
# 实验沙箱的隔离探针：打一份带探针的测试包（src/dev/labProbe.ts），在真窗口里测 iframe、Worker、原生口子、往外跳，结果打印出来。
# 再让这份包的 --mcp、--lab-check 走一遍检查器。用法：bash scripts/lab-probe.sh [--release]（docs/testing.md「实验沙箱探针」）。测完删掉这份包。
set -euo pipefail
cd "$(dirname "$0")/.."
bash scripts/pdfium.sh
bash scripts/engine-web.sh
KIND=debug
FLAGS=(--debug)
if [ "${1:-}" = "--release" ]; then
  KIND=release
  FLAGS=()
fi
pnpm tauri build ${FLAGS[@]+"${FLAGS[@]}"} --bundles app --no-sign --config '{"identifier":"com.elenskye.pith.check","productName":"Pith Check","build":{"beforeBuildCommand":"NODE_ENV=development VITE_PITH_PERF=lab pnpm exec vite build --mode development"},"bundle":{"macOS":{"signingIdentity":null}}}'
APP="target/$KIND/bundle/macos/Pith Check.app"
DATA="$(mktemp -d)"
clean() {
  pkill -f "$PWD/$APP/Contents/MacOS/" || true
  rm -rf "$APP" "$DATA"
}
trap clean EXIT
codesign --force --deep -s - "$APP"
# 要开在最前面：被挡住的窗口，系统把定时器越压越慢，测不完
open -n --env "PITH_DATA_DIR=$DATA" "$APP"
python3 - <<'PY'
import http.server, sys, threading
hits = []
class H(http.server.BaseHTTPRequestHandler):
    def reply(self, body=b"<script>parent.postMessage({ escaped: true }, '*')</script>"):
        self.send_response(200)
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(body)
    def do_GET(self):
        hits.append(self.path)
        self.reply()
    def do_POST(self):
        text = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        self.reply(b"")
        print(text, flush=True)
        if self.path == "/result":
            print("打到本机服务上的请求：", hits, flush=True)
            threading.Thread(target=server.shutdown).start()
    def log_message(self, *a): pass
server = http.server.ThreadingHTTPServer(("127.0.0.1", 7788), H)
late = []
timer = threading.Timer(75, lambda: (late.append(1), server.shutdown()))
timer.daemon = True
timer.start()
server.serve_forever()
if late:
    sys.exit("一分多钟没有完：窗口被挡住了就再跑一次")
PY
pkill -f "$PWD/$APP/Contents/MacOS/" || true
PITH_BIN="$PWD/$APP/Contents/MacOS/pith" cargo test -p pith --test lab_mcp -- --nocapture
