#!/usr/bin/env bash
# PDFium（engine-pdf 的 `pdfium` feature，静态链接）：把 engine-pdf 自己那份 APFS 克隆（cp -c，不多占空间）到
# src-tauri/vendor/pdfium（不进 Git），.cargo/config.toml 指过去（总仓库 decisions/0012，照 Pomelo 的 scripts/pdfium.sh）。
# 已经有了就跳过。engine-pdf 换了 PDFium 的版本：删掉 src-tauri/vendor/pdfium 再跑一次。
set -euo pipefail
cd "$(dirname "$0")/.."
SRC=${ENGINE_PDF_DIR:-$HOME/Documents/GitHub/personal-engine-studio/engine-pdf}/local/pdfium/pdfium-mac-arm64
DST=src-tauri/vendor/pdfium
if [ -f "$DST/lib/libpdfium.a" ]; then
  exit 0
fi
if [ ! -f "$SRC/lib/libpdfium.a" ]; then
  echo "没找到 engine-pdf 的 PDFium（$SRC）：先照 engine-pdf 的 README「开发」准备好" >&2
  exit 1
fi
mkdir -p "$DST/lib"
cp -c "$SRC/lib/libpdfium.a" "$DST/lib/"
cp -c "$SRC/LICENSE" "$DST/"
echo "PDFium 已克隆到 $DST"
