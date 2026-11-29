#!/usr/bin/env bash
# engine-pdf 的 Web 套件（阅读器用的 EditorViewer、AppMarks……）：钉 engine-pdf 的 tag（1.2.0 第 7 期起）。
# 那个 tag 编译好的 dist/ 和 package.json 放在 src/vendor/engine-pdf-web/，带 VERSION、SHA256SUMS，进 Git、不手改
# （照 src/vendor/pith/ 的样子）；package.json 用 link: 指这里，pdfjs-dist 用 Pith 自己那份。
#
#   bash scripts/engine-web.sh                 核对 vendor 没被改过（pnpm dev、build、check、app:* 先跑）
#   bash scripts/engine-web.sh --sync v0.10.0  从本机 engine-pdf 仓库取这个 tag 的 web/（git archive），照它的锁文件装、编译，换掉 vendor
#
# 换 tag 要和 src-tauri/Cargo.toml 的 engine-pdf 一起改，tag 先推上 GitHub（总仓库 decisions/0009）。
set -euo pipefail
cd "$(dirname "$0")/.."
DST=src/vendor/engine-pdf-web

if [ "${1:-}" = "--sync" ]; then
  TAG=${2:?要给 tag，如 v0.10.0}
  ENGINE=${ENGINE_PDF_DIR:-$HOME/Documents/GitHub/personal-engine-studio/engine-pdf}
  COMMIT=$(git -C "$ENGINE" rev-parse "refs/tags/$TAG^{commit}")
  TMP=$(mktemp -d "${TMPDIR:-/tmp}/pith-engine-web.XXXXXX")
  trap 'rm -rf "$TMP"' EXIT
  git -C "$ENGINE" archive "$TAG" web | tar -x -C "$TMP"
  pnpm --dir "$TMP/web" install --frozen-lockfile >/dev/null
  pnpm --dir "$TMP/web" run build >/dev/null
  rm -rf "$DST"
  mkdir -p "$DST"
  cp -R "$TMP/web/dist" "$DST/dist"
  cp "$TMP/web/package.json" "$DST/package.json"
  printf 'engine: engine-pdf/web\ntag: %s\ncommit: %s\n' "$TAG" "$COMMIT" >"$DST/VERSION"
  (cd "$DST" && find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort | while read -r f; do shasum -a 256 "$f"; done >SHA256SUMS)
  echo "engine-pdf 的 Web 套件换成 $TAG（$COMMIT）"
  exit 0
fi

if [ ! -f "$DST/SHA256SUMS" ]; then
  echo "没有 $DST：先跑 bash scripts/engine-web.sh --sync <tag>" >&2
  exit 1
fi
if ! (cd "$DST" && shasum -a 256 -c --quiet SHA256SUMS); then
  echo "$DST 被改过：这里不手改，要改回 engine-pdf 发版再 --sync" >&2
  exit 1
fi
