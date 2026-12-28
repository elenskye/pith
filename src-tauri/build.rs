use std::path::{Path, PathBuf};

fn main() {
    embed_init_templates();
    // engine-image 的表格识别带一段 Swift，并发库按 @rpath 找，系统自带的在这里（和 agent-engine 的 `cli/build.rs` 一样）
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    }
    tauri_build::build()
}

/// 初始化项目的模板：`defaults/init/<类型>/` 下的文件全部编进 App。
/// 加一种类型 = 加一个文件夹，不改 Rust（`project::init` 照这里列出的文件认类型）。
fn embed_init_templates() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("defaults/init");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut out = String::from("pub static FILES: &[(&str, &str)] = &[\n");
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let rel = f.strip_prefix(&root).expect("模板在 defaults/init 下").to_string_lossy().replace('\\', "/");
        out.push_str(&format!("    ({rel:?}, include_str!({:?})),\n", f.display().to_string()));
    }
    out.push_str("];\n");
    let dest = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("init_templates.rs");
    std::fs::write(dest, out).expect("写不出 init_templates.rs");
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            println!("cargo:rerun-if-changed={}", p.display());
            walk(&p, out);
        } else if p.file_name().is_some_and(|n| n != ".DS_Store") {
            out.push(p);
        }
    }
}
