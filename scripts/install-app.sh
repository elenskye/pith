#!/usr/bin/env bash
# Build the release .app and install it to /Applications (replacing the old one).
# The installed app is the only one that uses the real data dir (~/Pith); its own startup
# migration backs up data first.
set -euo pipefail
cd "$(dirname "$0")/.."

# Signed with the fixed self-signed certificate (tauri.conf.json bundle.macOS.signingIdentity) so
# macOS sees every update as the same app: the keychain item (the API key) stays readable.
# The certificate does not have to be trusted for this (hence no -v): signing works and the app's
# designated requirement is "identifier + this certificate" either way.
if ! security find-identity -p codesigning | grep -q "Pith Self-Signed"; then
  echo "缺少签名证书 Pith Self-Signed（钥匙串访问 → 证书助理 → 创建证书：自签名根证书、代码签名，见 docs/decisions/acceptance.md）" >&2
  exit 1
fi

bash scripts/clean-build.sh --auto
bash scripts/pdfium.sh
bash scripts/engine-web.sh
pnpm tauri build --bundles app

SRC="target/release/bundle/macos/Pith.app"
DST="/Applications/Pith.app"
RUNNING="$DST/Contents/MacOS/"

# The window app, not the `--mcp` helpers that AI clients keep open, nor a lab check that ends within seconds.
window_open() { ps -axo args= | grep "^$RUNNING" | grep -v -e " --mcp" -e " --lab-check" >/dev/null; }

if window_open; then
  osascript -e "quit app \"$DST\"" >/dev/null 2>&1 || true
  for _ in $(seq 1 20); do
    window_open || break
    sleep 0.5
  done
  if window_open; then
    echo "「应用程序」里的 Pith 还在运行，请先退出它再装" >&2
    exit 1
  fi
fi
# Running helpers keep the old binary until their client ends, which is only safe while the schema
# is unchanged: SQL is embedded, so the newest migration's first line must be in the old binary.
if pgrep -f "^$RUNNING.* --mcp" >/dev/null; then
  NEWEST="$(ls src-tauri/migrations/*.sql | tail -1)"
  if ! LC_ALL=C grep -aqF -- "$(head -1 "$NEWEST")" "$DST/Contents/MacOS/pith"; then
    echo "这一版改了数据库，请先退出正连着 Pith MCP 的客户端再装" >&2
    exit 1
  fi
fi
# Move (not copy): leaving the build output behind makes macOS list a second, real-data-using app.
if [ -e "$DST" ]; then
  OLD="$(mktemp -d)/Pith.app"
  mv "$DST" "$OLD"
fi
mv "$SRC" "$DST"
codesign --verify --strict "$DST"
echo "已安装：$DST"
