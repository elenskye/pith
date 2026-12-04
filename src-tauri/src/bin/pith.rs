//! 命令行 `pith`（装成 `~/.local/bin/pith`）。逻辑和规矩都在 `src/cli/mod.rs`。

fn main() {
    std::process::exit(pith_lib::cli::main());
}
