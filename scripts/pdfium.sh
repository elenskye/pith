#!/usr/bin/env bash
# PDFium（engine-pdf 的 `pdfium` feature，静态链接）：把 agent-engine 的那份（local/pdf/pdfium/）APFS 克隆（cp -c，不多占空间）到
# src-tauri/vendor/pdfium（不进 Git），.cargo/config.toml 指过去（agent-engine `CLAUDE.md`「三」「引擎带的大文件」）。
# 已经有了就跳过。agent-engine 换了 PDFium 的版本：删掉 src-tauri/vendor/pdfium 再跑一次。
set -euo pipefail
cd "$(dirname "$0")/.."
# agent-engine 默认是本仓库旁边的那个文件夹（../agent-engine），挪了地方用 AGENT_ENGINE_DIR 指
SRC=${AGENT_ENGINE_DIR:-$(cd .. && pwd)/agent-engine}/local/pdf/pdfium/pdfium-mac-arm64
DST=src-tauri/vendor/pdfium
if [ -f "$DST/lib/libpdfium.a" ]; then
  exit 0
fi
if [ ! -f "$SRC/lib/libpdfium.a" ]; then
  echo "没找到 agent-engine 的 PDFium（$SRC）：先照 agent-engine engines/pdf/README.md「开发」准备好" >&2
  exit 1
fi
mkdir -p "$DST/lib"
cp -c "$SRC/lib/libpdfium.a" "$DST/lib/"
cp -c "$SRC/LICENSE" "$DST/"
echo "PDFium 已克隆到 $DST"
