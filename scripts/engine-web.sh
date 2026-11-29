#!/usr/bin/env bash
# engine-pdf 的 Web 套件（阅读器用的 EditorViewer、AppMarks……，1.2.0 第 4 期）：package.json 用 link: 指本机的
# engine-pdf/web（还没推上 GitHub 的 v0.9.0；第 7 期改钉 tag，照总仓库 decisions/0009 的 [patch] 规矩）。
# 套件交出来的是 dist/（tsc 编译的），这里在它的源文件比 dist 新时编译一次；没装依赖就照它的锁文件装。
set -euo pipefail
cd "$(dirname "$0")/.."
WEB=${ENGINE_PDF_DIR:-$HOME/Documents/GitHub/personal-engine-studio/engine-pdf}/web
if [ ! -f "$WEB/package.json" ]; then
  echo "没找到 engine-pdf 的 Web 套件（$WEB）" >&2
  exit 1
fi
[ -d "$WEB/node_modules" ] || pnpm --dir "$WEB" install --frozen-lockfile >/dev/null
if [ ! -f "$WEB/dist/index.js" ] || [ -n "$(find "$WEB/src" -newer "$WEB/dist/index.js" -name '*.ts' -print -quit)" ]; then
  pnpm --dir "$WEB" run build >/dev/null
  echo "engine-pdf 的 Web 套件已编译"
fi
