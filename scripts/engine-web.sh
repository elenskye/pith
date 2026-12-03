#!/usr/bin/env bash
# PDF 阅读器的 Web 套件（EditorViewer、AppMarks……）。2.0.0 起是 Pith 自己的一份（decisions/0053「阅读器套件 Pith、
# Pomelo 各存各的，不留在引擎里」）：源码在 src/vendor/engine-pdf-web/source/（原 engine-pdf v1.0.3 的 web/），编译好的
# dist/ 和 package.json 在旁边，都进 Git，带 VERSION、SHA256SUMS。package.json 用 link: 指这里，pdfjs-dist 用 Pith 自己那份。
#
#   bash scripts/engine-web.sh           核对 dist 和源码没被单独改过（pnpm dev、build、check、app:* 先跑）
#   bash scripts/engine-web.sh --build   改了 source/ 以后：照它的锁文件装、编译，换掉 dist/，重写 SHA256SUMS
#   套件的测试（source/tests/，测的是编译好的 dist/）在 pnpm check 里跑
set -euo pipefail
cd "$(dirname "$0")/.."
DST=src/vendor/engine-pdf-web

sums() {
  (cd "$DST" && find . -type f ! -name SHA256SUMS ! -path './source/node_modules/*' ! -path './source/dist/*' | sed 's|^\./||' | LC_ALL=C sort | while read -r f; do shasum -a 256 "$f"; done >SHA256SUMS)
}

if [ "${1:-}" = "--build" ]; then
  TMP=$(mktemp -d "${TMPDIR:-/tmp}/pith-engine-web.XXXXXX")
  trap 'rm -rf "$TMP"' EXIT
  cp -R "$DST/source" "$TMP/web"
  rm -rf "$TMP/web/node_modules" "$TMP/web/dist"
  pnpm --dir "$TMP/web" install --frozen-lockfile >/dev/null
  pnpm --dir "$TMP/web" run build >/dev/null
  rm -rf "$DST/dist"
  cp -R "$TMP/web/dist" "$DST/dist"
  cp "$TMP/web/package.json" "$DST/package.json"
  printf '%s\n' 'kit: Pith 自己的 PDF 阅读器套件（源码 source/，源自 engine-pdf v1.0.3 的 web/，那边的提交 d492058；之后只在这里改）' >"$DST/VERSION"
  sums
  echo "阅读器套件编译好了：$DST/dist"
  exit 0
fi

if [ ! -f "$DST/SHA256SUMS" ]; then
  echo "没有 $DST/SHA256SUMS：先跑 bash scripts/engine-web.sh --build" >&2
  exit 1
fi
if ! (cd "$DST" && shasum -a 256 -c --quiet SHA256SUMS); then
  echo "$DST 和 SHA256SUMS 对不上：改源码在 source/，改完跑 bash scripts/engine-web.sh --build" >&2
  exit 1
fi
