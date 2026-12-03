#!/usr/bin/env bash
# 装命令行 `pith`（src-tauri/src/cli/）到 ~/.local/bin/pith，给外面的 Agent 查知识库。
#   默认正式版（读 ~/Pith）：pnpm app:install 装完 App 跑这个；
#   --debug 调试版（读 ~/Pith Dev）：pnpm cli:install。再装一次正式版就换回来。
set -euo pipefail
cd "$(dirname "$0")/.."

profile=release
[ "${1:-}" = "--debug" ] && profile=debug
if [ "$profile" = release ]; then
  cargo build --release -p pith --bin pith-cli
else
  cargo build -p pith --bin pith-cli
fi
mkdir -p "$HOME/.local/bin"
install -m 755 "target/$profile/pith-cli" "$HOME/.local/bin/pith"
echo "已安装：~/.local/bin/pith（$("$HOME/.local/bin/pith" --version)，$([ "$profile" = release ] && echo "正式版，读 ~/Pith" || echo "调试版，读 ~/Pith Dev")）"
