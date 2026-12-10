//! 命令行，调试 Word 模板用。永不改写输入文件。排版、核对、看结构用 `engine call word_format` / `word_check` / `word_outline`。
//!   pith-word dotm <输出.dotm> --bas <模块.bas> --ribbon <customUI.xml>
//!   pith-word vba-dump <vbaProject.bin>

use std::path::Path;
use std::process::ExitCode;

use pith_word::{template, vba};

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{path}：{e}"))
}

fn write_new(path: &str, bytes: &[u8]) -> Result<(), String> {
    if Path::new(path).exists() {
        return Err(format!("拒绝覆盖已存在的文件：{path}"));
    }
    std::fs::write(path, bytes).map_err(|e| format!("{path}：{e}"))
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let usage = || "用法见 src/main.rs 文件头".to_string();
    match args.first().map(String::as_str) {
        Some("dotm") => {
            let out = args.get(1).ok_or_else(usage)?;
            let text = |k: &str| -> Result<String, String> { Ok(String::from_utf8_lossy(&read(arg(args, k).ok_or_else(usage)?)?).into_owned()) };
            let code: String = text("--bas")?.lines().filter(|l| !l.starts_with("Attribute VB_")).collect::<Vec<_>>().join("\n");
            let project = vba::Project::word("Pith", vec![vba::Module { name: "PithMain".into(), kind: vba::ModuleKind::Standard, code }]);
            let ribbon = text("--ribbon")?;
            // 选项卡图片：--ribbon 同目录下 images/*.png
            let img_dir = arg(args, "--ribbon").and_then(|r| Path::new(r).parent()).map(|d| d.join("images"));
            let mut owned: Vec<(String, Vec<u8>)> = Vec::new();
            if let Some(Ok(rd)) = img_dir.as_ref().map(std::fs::read_dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().is_some_and(|x| x == "png") {
                        owned.push((p.file_stem().unwrap_or_default().to_string_lossy().to_string(), std::fs::read(&p).map_err(|e| format!("{}：{e}", p.display()))?));
                    }
                }
            }
            owned.sort();
            let images: Vec<(&str, &[u8])> = owned.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
            let bytes = template::build_dotm(&template::Template { project: &project, ribbon: &ribbon, images: &images, note: "Pith" })?;
            write_new(out, &bytes)?;
            println!("已生成 {out}");
            Ok(ExitCode::SUCCESS)
        }
        Some("vba-dump") => {
            print!("{}", vba::dump(&read(args.get(1).ok_or_else(usage)?)?)?);
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(usage()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("错误：{e}");
            ExitCode::from(2)
        }
    }
}
