//! 对话附件只记路径；图片另外留一份给模型看的图。
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::State;
use tauri_plugin_opener::OpenerExt;

use super::refs::Ref;
use crate::project::roots::Fence;
use crate::{AppHandle, AppState};

pub fn kind(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "pdf" => "pdf",
        "doc" | "docx" | "docm" | "dot" | "dotx" | "dotm" | "odt" | "pages" => "word",
        "xls" | "xlsx" | "xlsm" | "xlsb" | "xltx" | "ods" | "numbers" | "csv" | "tsv" => "excel",
        "pptx" | "pptm" | "potx" | "ppsx" | "ppt" | "key" => "ppt",
        "html" | "htm" | "xhtml" => "web",
        "txt" | "text" | "md" | "markdown" | "mdown" | "mkd" | "mkdn" | "mdwn" | "epub" | "srt" | "vtt" | "rtf"
        | "log" | "json" | "jsonl" | "xml" | "yaml" | "yml" | "toml" | "ini" | "sql" | "rs" | "py" | "js" | "jsx" | "ts" | "tsx" | "ipynb"
        | "java" | "kt" | "c" | "cpp" | "cxx" | "cc" | "h" | "hpp" | "cs" | "go" | "swift" | "m" | "mm" | "sh" | "zsh" | "ps1" | "bat" | "rb" | "r" | "php" | "lua" | "pl" | "css" | "tex" => "txt",
        // 录音和带音轨的视频：只记路径，解不解得了由引擎说
        "m4a" | "mp3" | "wav" | "aac" | "flac" | "aif" | "aiff" | "aifc" | "caf" | "amr" | "m4b" | "mp4" | "m4v" | "mov" => "audio",
        // AVIF、BMP 系统的 sips 能转成给模型看的那份；知识库收图照旧只认 `EXTENSIONS`
        "avif" | "bmp" => "image",
        e if crate::kb::images::EXTENSIONS.contains(&e) => "image",
        _ => return None,
    })
}

pub fn check(fence: &Fence, path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("拿不到本机文件路径。".into());
    }
    let path = path.canonicalize().map_err(|_| format!("找不到「{}」了。", path.file_name().unwrap_or_default().to_string_lossy()))?;
    fence.check_file(&path)?;
    if !path.is_file() {
        return Err("只能附文件。".into());
    }
    kind(&path).ok_or("这种文件还不能读。")?;
    Ok(path)
}

#[derive(Serialize)]
pub struct File {
    path: String,
    title: String,
    image: bool,
}

#[derive(Serialize)]
pub struct Dropped {
    files: Vec<File>,
    errors: Vec<String>,
}

#[cfg(target_os = "macos")]
fn pasteboard_paths(board: &objc2_app_kit::NSPasteboard) -> Vec<PathBuf> {
    use objc2_app_kit::NSPasteboardTypeFileURL;
    use objc2_foundation::NSURL;
    board.pasteboardItems().into_iter().flat_map(|items| {
        items.iter().filter_map(|item| {
            let text = item.stringForType(unsafe { NSPasteboardTypeFileURL })?;
            let url = NSURL::URLWithString(&text)?;
            if !url.isFileURL() { return None; }
            Some(PathBuf::from(url.path()?.to_string()))
        }).collect::<Vec<_>>()
    }).collect()
}

/// 网页给的名字和剪贴板里的路径是不是同一个：中文、重音的写法（NFC / NFD）两边可能不同
#[cfg(target_os = "macos")]
fn same_name(a: &str, b: &str) -> bool {
    use objc2_foundation::NSString;
    let norm = |s: &str| NSString::from_str(s).precomposedStringWithCanonicalMapping().to_string();
    a == b || norm(a) == norm(b)
}

/// 一个个核对，能附的和不能附的分开
fn gather(fence: &Fence, paths: Vec<PathBuf>) -> Dropped {
    let mut result = Dropped { files: Vec::new(), errors: Vec::new() };
    for path in paths {
        match check(fence, &path) {
            Ok(path) => result.files.push(File { title: path.file_name().unwrap().to_string_lossy().into_owned(),
                image: kind(&path) == Some("image"), path: path.to_string_lossy().into_owned() }),
            Err(e) => result.errors.push(e),
        }
    }
    result
}

/// 「附件」按钮：系统对话框里选的
#[tauri::command]
pub fn chat_attach_pick(state: State<AppState>, paths: Vec<String>) -> Result<Dropped, String> {
    let fence = state.with_db(|c| Ok(crate::project::fence(c, &state.paths.root)))?;
    Ok(gather(&fence, paths.into_iter().map(PathBuf::from).collect()))
}

#[tauri::command]
pub fn chat_attach_drop(window: crate::WebviewWindow, state: State<AppState>, names: Vec<String>) -> Result<Dropped, String> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSPasteboard, NSPasteboardNameDrag};
        let board = NSPasteboard::pasteboardWithName(unsafe { NSPasteboardNameDrag });
        let mut paths = pasteboard_paths(&board);
        let fence = state.with_db(|c| Ok(crate::project::fence(c, &state.paths.root)))?;
        let mut found = Vec::new();
        let mut lost = Vec::new();
        for name in names {
            let Some(i) = paths.iter().position(|p| p.file_name().is_some_and(|n| same_name(&n.to_string_lossy(), &name))) else {
                lost.push("拿不到本机文件路径。".into());
                continue;
            };
            found.push(paths.remove(i));
        }
        let mut result = gather(&fence, found);
        result.errors.extend(lost);
        // 从 Finder 拖完窗口还在后面，自己到前面来：接着打字、点发送不用先点一下激活
        let _ = window.set_focus();
        Ok(result)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, state, names);
        Err("这个系统还不支持拖入附件。".into())
    }
}

#[tauri::command]
pub fn chat_attach_exists(state: State<AppState>, paths: Vec<String>) -> Result<Vec<bool>, String> {
    let fence = state.with_db(|c| Ok(crate::project::fence(c, &state.paths.root)))?;
    Ok(paths.iter().map(|p| check(&fence, Path::new(p)).is_ok()).collect())
}

#[tauri::command]
pub fn chat_attach_open(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    let fence = state.with_db(|c| Ok(crate::project::fence(c, &state.paths.root)))?;
    let path = check(&fence, Path::new(&path))?;
    app.opener().open_path(path.to_string_lossy().into_owned(), None::<&str>).map_err(|_| "打不开附件。".into())
}

pub async fn prepare_refs(state: &AppState, refs: Option<Vec<Ref>>) -> Result<Vec<Ref>, String> {
    let mut refs = refs.unwrap_or_default();
    if !refs.iter().any(|r| r.kind == "file") {
        return Ok(refs);
    }
    let fence = state.with_db(|c| Ok(crate::project::fence(c, &state.paths.root)))?;
    let images = state.paths.chat_images.clone();
    tauri::async_runtime::spawn_blocking(move || {
        prepare(&fence, &images, &mut refs)?;
        Ok(refs)
    }).await.map_err(|_| "附件准备失败。".to_string())?
}

pub fn prepare(fence: &Fence, images: &Path, refs: &mut [Ref]) -> Result<(), String> {
    if refs.iter().filter(|r| r.kind == "file").count() > 10 {
        return Err("一句最多附 10 个文件。".into());
    }
    for r in refs.iter_mut().filter(|r| r.kind == "file") {
        let path = check(fence, Path::new(r.path.as_deref().unwrap_or("")))?;
        r.uid.clear();
        r.title = path.file_name().unwrap().to_string_lossy().into_owned();
        r.path = Some(path.to_string_lossy().into_owned());
        r.image = None;
    }
    let pictures = refs.iter_mut().filter(|r| r.kind == "file" && r.path.as_deref().and_then(|p| kind(Path::new(p))) == Some("image")).collect::<Vec<_>>();
    if pictures.len() > 8 {
        return Err("一句最多附 8 张图片。".into());
    }
    for r in pictures {
        let path = Path::new(r.path.as_deref().unwrap());
        // 缩图、转换都从这一份字节来，不再按路径读第二次
        let original = read_checked(fence, path)?;
        let (bytes, media) = match shrink_bytes(path, &original).map_err(|e| { eprintln!("附件图片缩不了：{e}"); "图片缩不了。" })? {
            Some(b) => (b, "image/jpeg"),
            None => {
                let (mut bytes, mut ext) = crate::kb::images::usable(&original).map_err(|_| "图片转不了。")?;
                // 给模型看的那份只存 PNG、JPEG、GIF；引擎工具用的是原件（`engines::resolve`）
                if ext == "webp" {
                    bytes = crate::kb::images::to_jpeg(&bytes).map_err(|_| "图片转不了。")?;
                    ext = "jpg";
                }
                let media = match ext { "png" => "image/png", "gif" => "image/gif", _ => "image/jpeg" };
                (bytes, media)
            }
        };
        if bytes.len() > 3_500_000 { return Err("图片太大，缩不了。".into()); }
        r.image = Some(crate::gateway::images::save(images, bytes, media, "").map_err(|_| "存不了附件图片。")?);
    }
    Ok(())
}

/// 检查过的图片：不跟链接打开，核对打开的就是检查时那一份、现在还过得了检查，交回读到的字节
fn read_checked(fence: &Fence, path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let unreadable = || "读不了图片。".to_string();
    let mut file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|_| unreadable())?;
    let opened = file.metadata().map_err(|_| unreadable())?;
    let again = check(fence, path)?;
    let now = std::fs::metadata(&again).map_err(|_| unreadable())?;
    if !opened.is_file() || again != path || (opened.dev(), opened.ino()) != (now.dev(), now.ino()) {
        return Err(unreadable());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|_| unreadable())?;
    Ok(bytes)
}

/// 用读到的字节缩图：放一份独占的临时副本给 sips，缩完删掉
fn shrink_bytes(path: &Path, bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    use std::io::Write;
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = std::env::temp_dir().join(format!("pith-attach-{}.{ext}", crate::common::new_uid()?));
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp).and_then(|mut f| f.write_all(bytes));
    let out = written.map_err(|e| e.to_string()).and_then(|()| crate::web::shrink_checked(&temp));
    let _ = std::fs::remove_file(&temp);
    out
}

/// 附了文件就先加载的引擎工具（`image_crop` 只有看得了图的模型有，`Toolbox` 里滤）
pub fn tools(refs: &[Ref]) -> Vec<String> {
    let mut out = Vec::new();
    for r in refs.iter().filter(|r| r.kind == "file") {
        let Some(k) = r.path.as_deref().and_then(|p| kind(Path::new(p))) else { continue };
        let actions: &[&str] = match k {
            "web" => &["extract"],
            "image" => &["info", "ocr", "find", "crop"],
            "audio" => &["info", "read", "find", "transcribe"],
            _ => &["read", "find"],
        };
        for action in actions {
            let name = format!("{k}_{action}");
            if !out.contains(&name) { out.push(name); }
        }
    }
    out
}

pub fn note(refs: &[Ref], image_sent: impl Fn(&Ref) -> bool) -> Option<String> {
    let list: Vec<_> = refs.iter().filter(|r| r.kind == "file").map(|r| {
        let k = r.path.as_deref().and_then(|p| kind(Path::new(p))).unwrap_or("txt");
        let how = if k == "image" {
            let ocr = format!("取字用 image_ocr，file 写 {}", r.uid);
            if image_sent(r) { format!("图片在后面，{ocr}。") } else { format!("图片已不再发，{ocr}，要看请站主重新附入。") }
        } else if k == "audio" {
            format!("录音，file 写 {}：audio_info 看有没有转好的稿，有就 audio_read 读，没有先 audio_transcribe 转。", r.uid)
        } else if k == "web" { format!("HTML 文档，用 web_extract，file 写 {}。", r.uid) } else { format!("{k} 文档，用 {k}_read，file 写 {}。", r.uid) };
        format!("{}「{}」（{how}）", r.uid, r.title)
    }).collect();
    (!list.is_empty()).then(|| format!("（站主附了：{}）", list.join("、")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{body, compact, refs, run, store};
    use crate::db::tests::{memory_db, temp_dir};
    use crate::engines::{Caller, Scope};
    use crate::gateway::{Part, images};
    use crate::paths::DataPaths;
    use serde_json::json;

    fn file_ref(path: &Path) -> Ref {
        Ref { kind: "file".into(), uid: String::new(), title: path.file_name().unwrap().to_string_lossy().into_owned(),
            path: Some(path.to_string_lossy().into_owned()), image: None }
    }

    #[test]
    fn picked_files_split_into_usable_and_refused() {
        let dir = temp_dir("attach-pick");
        let home = dir.join("home");
        let fence = Fence::new(&home, &home.join("data"), &home.join("Studio"));
        for rel in ["Desktop/a.pdf", "Desktop/b.PNG", "Desktop/c.bin", "Zotero/d.pdf"] {
            std::fs::create_dir_all(home.join(rel).parent().unwrap()).unwrap();
            std::fs::write(home.join(rel), "x").unwrap();
        }
        let got = gather(&fence, ["Desktop/a.pdf", "Zotero/d.pdf", "Desktop/b.PNG", "Desktop/c.bin", "Desktop/gone.pdf"].map(|r| home.join(r)).to_vec());
        assert_eq!(got.files.iter().map(|f| (f.title.as_str(), f.image)).collect::<Vec<_>>(), [("a.pdf", false), ("b.PNG", true)]);
        assert_eq!(got.errors.len(), 3);
    }

    #[test]
    fn attachment_fence_checks_real_files_again() {
        let dir = temp_dir("attach-fence");
        let home = dir.join("home");
        let data = home.join("custom-data");
        let studio = data.join("Studio");
        let fence = Fence::new(&home, &data, &studio);
        for (rel, allowed) in [
            ("Zotero/a.txt", false), ("Pith/a.txt", false), ("Documents/Sandbox/Pith Dev/a.txt", false),
            ("custom-data/a.txt", false), ("Library/Application Support/a.txt", false),
            ("Library/Mobile Documents/Cloud/a.txt", true), ("Library/CloudStorage/Cloud/a.txt", true),
            (".config/a.txt", false), ("custom-data/Studio/Notes/a.txt", true),
            ("Documents/a.txt", true), ("Documents/a.nonsense", false), ("Documents/a.pptx", true),
        ] {
            let p = home.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "文字").unwrap();
            assert_eq!(check(&fence, &p).is_ok(), allowed, "{rel}");
        }
        assert!(check(&fence, &home.join("Documents")).is_err());
        #[cfg(unix)]
        {
            let link = home.join("Documents/link.txt");
            std::os::unix::fs::symlink(home.join("Zotero/a.txt"), &link).unwrap();
            assert!(check(&fence, &link).is_err());
            let p = check(&fence, &home.join("Documents/a.txt")).unwrap();
            std::fs::remove_file(&p).unwrap();
            std::os::unix::fs::symlink(home.join("Zotero/a.txt"), &p).unwrap();
            assert!(check(&fence, &p).is_err());
        }
    }

    #[test]
    fn ppt_attachment_formats_and_decks() {
        let dir = crate::db::tests::temp_dir("attach-ppt");
        let root = dir.canonicalize().unwrap();
        let studio = root.join("Studio");
        let deck = studio.join("Decks/汇报");
        std::fs::create_dir_all(deck.join(".pith")).unwrap();
        let fence = Fence::new(&root, &root.join("data"), &studio);
        let mut refs = Vec::new();
        for ext in ["pptx", "pptm", "potx", "ppsx", "ppt", "key"] {
            let path = deck.join(format!("汇报-v1.{ext}"));
            std::fs::write(&path, b"ppt").unwrap();
            assert_eq!(kind(&check(&fence, &path).unwrap()), Some("ppt"));
            refs.push(file_ref(&path));
        }
        assert_eq!(tools(&refs), ["ppt_read", "ppt_find"]);
        std::fs::create_dir(deck.join("包.key")).unwrap();
        assert!(check(&fence, &deck.join("包.key")).is_err());
        let hidden = deck.join(".pith/draft.pptx");
        std::fs::write(&hidden, b"draft").unwrap();
        assert!(check(&fence, &hidden).is_err());
        assert!(fence.check(&deck, &[]).is_err());
    }

    /// 录音、视频只记路径（文件多大都不读进来），AVIF、BMP 转得成给模型看的那份；转不了的如实退回
    #[test]
    fn audio_attaches_by_path_and_new_image_formats_convert() {
        let dir = temp_dir("attach-media");
        let root = dir.canonicalize().unwrap();
        let fence = Fence::new(&root, &root.join("data"), &root.join("Studio"));
        let cache = root.join("chat-images");
        let mut refs = Vec::new();
        for name in ["访谈.m4a", "a.MP3", "b.wav", "c.flac", "讲座.mp4", "d.mov"] {
            // 稀疏的 3 GB：真读进来这条测试会慢得看得出来
            let path = root.join(name);
            std::fs::File::create(&path).unwrap().set_len(3 << 30).unwrap();
            assert_eq!(kind(&path), Some("audio"), "{name}");
            refs.push(file_ref(&path));
        }
        prepare(&fence, &cache, &mut refs).unwrap();
        assert!(refs.iter().all(|r| r.image.is_none()) && !cache.exists());
        assert_eq!(tools(&refs), ["audio_info", "audio_read", "audio_find", "audio_transcribe"]);
        refs.truncate(1);
        refs[0].uid = "ATT-1".into();
        let said = note(&refs, |_| true).unwrap();
        assert!(said.contains("ATT-1「访谈.m4a」") && said.contains("audio_transcribe") && !said.contains("audio_transcribe_cloud"), "{said}");
        assert!(!gather(&fence, vec![root.join("访谈.m4a")]).files[0].image);

        // 24×16 的 BMP，再用 sips 转一份 AVIF
        let (w, h) = (24u32, 16u32);
        let mut bmp = b"BM".to_vec();
        for n in [54 + w * h * 3, 0, 54, 40, w, h, 1 | 24 << 16, 0, w * h * 3, 2835, 2835, 0, 0] { bmp.extend(n.to_le_bytes()); }
        bmp.extend(std::iter::repeat_n([200u8, 120, 30], (w * h) as usize).flatten());
        let (a, b) = (root.join("a.bmp"), root.join("a.avif"));
        std::fs::write(&a, bmp).unwrap();
        assert!(std::process::Command::new("/usr/bin/sips").args(["-s", "format", "avif"]).arg(&a).arg("--out").arg(&b).output().unwrap().status.success());
        let mut refs = [file_ref(&a), file_ref(&b)];
        prepare(&fence, &cache, &mut refs).unwrap();
        for r in &refs {
            assert_eq!(r.image.as_ref().map(|i| i.media_type.as_str()), Some("image/jpeg"), "{}", r.title);
        }
        assert_eq!(tools(&refs), ["image_info", "image_ocr", "image_find", "image_crop"]);
        std::fs::write(&b, b"not an image").unwrap();
        assert!(prepare(&fence, &cache, &mut [file_ref(&b)]).is_err());
    }

    #[test]
    fn attachment_numbers_follow_branch_and_retries_and_survive_compaction() {
        let dir = temp_dir("attach-branch");
        let db = std::sync::Mutex::new(memory_db());
        let uid = {
            let c = db.lock().unwrap();
            let uid = store::create(&c, "附件", "t").unwrap();
            let a = file_ref(&dir.join("a.txt"));
            let b = file_ref(&dir.join("b.pdf"));
            let mut pic = file_ref(&dir.join("image.png"));
            pic.image = Some(images::save(&dir, vec![1, 2, 3], "image/png", "").unwrap());
            for (i, files) in [vec![a.clone()], vec![a, b, pic]].into_iter().enumerate() {
                let conv = store::get(&c, &uid).unwrap();
                let you = body::you_body_with(&c, &dir, &conv, "读附件", "2026-12-19", None, None, &files).unwrap();
                assert_eq!(you["refs"][0]["uid"], "ATT-1");
                if i == 1 {
                    assert_eq!(you["refs"][1]["uid"], "ATT-2");
                    assert_eq!(you["refs"][2]["uid"], "ATT-3");
                }
                store::add_message(&c, &uid, "you", &you, "t").unwrap();
                store::add_message(&c, &uid, "pith", &json!({"paragraphs":["读好"]}), "t").unwrap();
            }
            uid
        };
        let (first, second, saved) = {
            let c = db.lock().unwrap();
            let conv = store::get(&c, &uid).unwrap();
            let second = conv.messages[2].clone();
            let (block, _) = compact::block(&c, "摘要", &conv.messages, &super::super::evidence::app_reads).unwrap();
            assert!(block.contains("ATT-1") && block.contains("ATT-2"));
            assert!(refs::named(&conv).is_empty());
            assert!(refs::read(&c, &conv, "ATT-1").is_err());
            (conv.messages[0].clone(), second.position, second.body)
        };
        let ask = run::Retry { position: second, text: "读附件".into(), command: None, env: None,
            refs: serde_json::from_value(saved["refs"].clone()).unwrap() };
        run::retry_in(&db, &dir, &uid, &ask, "2026-12-20", "t", || {}).unwrap();
        {
            let c = db.lock().unwrap();
            let conv = store::get(&c, &uid).unwrap();
            assert_eq!(conv.messages.last().unwrap().body, saved);
        }
        let position = store::get(&db.lock().unwrap(), &uid).unwrap().messages.last().unwrap().position;
        run::retry_in(&db, &dir, &uid, &run::Retry { position, text: "再读一次".into(), ..ask }, "2026-12-20", "t", || {}).unwrap();
        let c = db.lock().unwrap();
        let conv = store::get(&c, &uid).unwrap();
        assert_eq!(conv.messages.last().unwrap().body["refs"], saved["refs"]);
        store::add_variant(&c, &uid, first.position, "另一支", &json!({"text":"另一支"}), "t").unwrap();
        let conv = store::get(&c, &uid).unwrap();
        assert!(refs::attachments(&conv.messages).is_empty());
        let ref_c = file_ref(&dir.join("c.txt"));
        assert_eq!(refs::numbered(&conv, &[ref_c])[0].uid, "ATT-1");
        assert!(crate::engines::resolve(&c, &DataPaths::new(dir.join("data")), &Scope::default(), "ATT-2").is_err());
    }

    #[test]
    fn attachment_engine_reads_current_text_and_csv_and_reports_deleted() {
        let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else { return };
        let dir = temp_dir("attach-engine");
        let paths = DataPaths::new(dir.join("data"));
        let txt = dir.join("words.txt");
        let csv = dir.join("table.csv");
        std::fs::write(&txt, "最初文字").unwrap();
        std::fs::write(&csv, "word,value\naccess,42\n").unwrap();
        let c = std::sync::Mutex::new(memory_db());
        let mut refs = [file_ref(&txt), file_ref(&csv)];
        let fence = Fence::new(&dir, &paths.root, &paths.root.join("Studio"));
        prepare(&fence, &paths.chat_images, &mut refs).unwrap();
        refs[0].uid = "ATT-1".into();
        refs[1].uid = "ATT-2".into();
        let scope = Scope { attachments: refs.to_vec(), ..Default::default() };
        let caller = Caller { catalog: std::sync::Arc::new(catalog),
            resolve: Box::new(|id| crate::engines::resolve(&c.lock().unwrap(), &paths, &scope, id)),
            key: Box::new(|_| Ok(None)), meter: None, images: paths.chat_images.clone(), ledger: Some("off".into()) };
        std::fs::write(&txt, "修改后的文字").unwrap();
        let out = caller.call("txt_read", &json!({"file":"att-1"}), false, &|| false, None).unwrap();
        assert!(out.text.contains("修改后的文字") && !out.text.contains("最初文字"));
        let out = caller.call("excel_read", &json!({"file":"ATT-2"}), false, &|| false, None).unwrap();
        assert!(out.text.contains("42"), "{}", out.text);
        let project = dir.join("project");
        std::fs::create_dir(&project).unwrap();
        let files = crate::project::read::Files::new(vec![(project.canonicalize().unwrap(), true)]);
        let before = std::fs::read(&txt).unwrap();
        let edited = caller.call("txt_edit", &json!({"file":"ATT-1","edits":[{"old":"修改后的文字","new":"新稿"}]}), false, &|| false, None).unwrap();
        crate::project::write::place(&files, &edited.outputs, edited.source.as_deref(), edited.save_as.as_deref(), &|_| Ok(())).unwrap();
        assert_eq!(std::fs::read(&txt).unwrap(), before);
        assert_eq!(std::fs::read_to_string(project.join("words.txt")).unwrap().trim(), "新稿");
        std::fs::remove_file(&txt).unwrap();
        let e = caller.call("txt_read", &json!({"file":"ATT-1"}), false, &|| false, None).unwrap_err();
        assert!(e.contains("words.txt") && e.contains("重新附"));
    }

    /// ATT 编号只读：原件在项目能改的地方、没写 save_as 的退回并指出项目路径；另存、用项目路径、原件在项目外的照旧
    #[test]
    fn attachment_numbers_stay_read_only_inside_the_project() {
        use crate::chat::env::attachment_kept;
        let dir = temp_dir("attach-readonly");
        let root = dir.join("project");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let root = root.canonicalize().unwrap();
        let inside = root.join("sub/a.txt");
        let outside = dir.canonicalize().unwrap().join("b.txt");
        std::fs::write(&inside, "a").unwrap();
        std::fs::write(&outside, "b").unwrap();
        let files = crate::project::read::Files::new(vec![(root.clone(), true)]);
        let said = |src: &Path, save_as: Option<&str>| crate::engines::Said {
            source: Some(src.to_path_buf()), save_as: save_as.map(str::to_string),
            outputs: vec![crate::engines::Output { filename: "a.txt".into(), mime_type: "text/plain".into(), content: b"new".to_vec().into() }],
            ..Default::default()
        };
        let err = attachment_kept(&files, &json!({"file":"ATT-1"}), &said(&inside, None)).unwrap_err();
        assert!(err.contains("ATT-1 只读") && err.contains("`sub/a.txt`"), "{err}");
        assert!(attachment_kept(&files, &json!({"file":"ATT-1"}), &said(&inside, Some("c.txt"))).is_ok());
        assert!(attachment_kept(&files, &json!({"file":"ATT-1"}), &said(&inside, Some("sub/a.txt"))).is_err(), "save_as 写着原件也不行");
        assert!(attachment_kept(&files, &json!({"file":"sub/a.txt"}), &said(&inside, None)).is_ok());
        let mut out = said(&outside, None);
        out.outputs[0].filename = "b.txt".into();
        assert!(attachment_kept(&files, &json!({"file":"ATT-2"}), &out).is_ok());
    }

    #[test]
    fn attachment_external_project_source_is_never_overwritten() {
        let dir = temp_dir("attach-project");
        let root = dir.join("project");
        std::fs::create_dir(&root).unwrap();
        let source = dir.join("original.txt");
        std::fs::write(&source, b"original").unwrap();
        let source = source.canonicalize().unwrap();
        let files = crate::project::read::Files::new(vec![(root.canonicalize().unwrap(), true)]);
        let outputs = [crate::engines::Output { filename: "original.txt".into(), mime_type: "text/plain".into(), content: b"changed".to_vec().into() }];
        assert!(super::super::opened::target(&files, Some(&source), None).is_none());
        assert!(super::super::opened::target(&files, Some(&source), source.to_str()).is_none());
        assert!(crate::project::write::place(&files, &outputs, Some(&source), source.to_str(), &|_| Ok(())).is_err());
        use crate::project::undo;
        let data = dir.join("data");
        let rec = undo::git_for_tests().then(|| undo::Recorder::new(&data, "attach-project", vec![files.root.clone()]));
        crate::project::write::place(&files, &outputs, Some(&source), None, &|_| {
            if let Some(rec) = &rec { rec.ensure(); }
            Ok(())
        }).unwrap();
        assert_eq!(std::fs::read(&source).unwrap(), b"original");
        assert_eq!(std::fs::read(root.join("original.txt")).unwrap(), b"changed");
        if let Some(rec) = rec {
            assert_eq!(undo::undo(&data, None, &rec.finish().unwrap(), false).unwrap(), undo::Undone::Done(1));
            assert!(!root.join("original.txt").exists());
            assert_eq!(std::fs::read(&source).unwrap(), b"original");
        }
    }

    #[test]
    fn attachment_image_history_hydrates_caps_strips_and_sweeps() {
        let dir = temp_dir("attach-images");
        let c = memory_db();
        let uid = store::create(&c, "图", "t").unwrap();
        let mut r = file_ref(&dir.join("pic.png"));
        r.image = Some(images::save(&dir, vec![1, 2, 3], "image/png", "").unwrap());
        let conv = store::get(&c, &uid).unwrap();
        let you = body::you_body_with(&c, &dir, &conv, "看图", "2026-12-19", None, None, &[r]).unwrap();
        store::add_message(&c, &uid, "you", &you, "t").unwrap();
        let conv = store::get(&c, &uid).unwrap();
        let mut history = body::history(&conv);
        images::hydrate(&mut history, &dir);
        let Part::Image { image } = &history[0].parts[1] else { panic!() };
        assert_eq!(image.data.as_deref(), Some(&vec![1, 2, 3]));
        assert_eq!(image.label, "附件 ATT-1「pic.png」");
        let (block, _) = compact::block(&c, "摘要", &conv.messages, &super::super::evidence::app_reads).unwrap();
        assert!(block.contains("ATT-1") && block.contains("重新附入"));
        let mut mixed = history.clone();
        mixed.push(crate::gateway::Message { role: crate::gateway::Role::User, parts: vec![Part::ToolResult {
            call_id: "c".into(), output: "页图".into(), is_error: false, loaded: vec![], images: vec![image.clone()],
        }] });
        images::cap(&mut mixed, 1);
        assert!(matches!(&mixed[0].parts[1], Part::Text { text } if text.contains("没再发")));
        images::strip(&mut history);
        assert!(matches!(&history[0].parts[1], Part::Text { text } if text.contains("看不了")));
        assert_eq!(images::sweep_older(&c, &dir, std::time::Duration::ZERO).unwrap(), 0);
        store::delete(&c, &uid).unwrap();
        assert_eq!(images::sweep_older(&c, &dir, std::time::Duration::ZERO).unwrap(), 1);
    }

    #[test]
    fn image_attachments_reach_the_engine_as_originals() {
        let dir = temp_dir("attach-image-slots");
        let paths = DataPaths::new(dir.join("data"));
        let source = dir.join("image.heic");
        std::fs::write(&source, "原图".as_bytes()).unwrap();
        let mut r = file_ref(&source);
        r.uid = "ATT-1".into();
        let image = images::save(&paths.chat_images, vec![1, 2, 3], "image/jpeg", "附件 ATT-1").unwrap();
        // 给模型看的那份转成了 JPEG；引擎拿的还是原件
        r.image = Some(image);
        let scope = Scope { attachments: vec![r], ..Default::default() };
        let c = memory_db();
        for id in ["ATT-1", "att-1"] {
            assert_eq!(crate::engines::resolve(&c, &paths, &scope, id).unwrap(), source.canonicalize().unwrap());
        }
        std::fs::remove_file(source).unwrap();
        assert!(crate::engines::resolve(&c, &paths, &scope, "att-1").is_err());
    }

    /// 检查完以后图片被换成指向禁区的链接：不跟过去读；缓存里的图换成链接也当没有
    #[test]
    fn attachment_images_are_read_once_and_cache_links_are_refused() {
        let dir = temp_dir("attach-image-swap");
        let fence = Fence::new(&dir, &dir.join("data"), &dir.join("studio"));
        let secret = dir.join("Zotero/secret.png");
        std::fs::create_dir_all(secret.parent().unwrap()).unwrap();
        std::fs::write(&secret, "禁区").unwrap();
        let path = dir.join("pic.png");
        std::fs::write(&path, "图").unwrap();
        let checked = check(&fence, &path).unwrap();
        assert_eq!(read_checked(&fence, &checked).unwrap(), "图".as_bytes());
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&secret, &path).unwrap();
        assert!(read_checked(&fence, &checked).is_err());
        // 缓存
        let cache = dir.join("chat-images");
        let image = images::save(&cache, vec![1, 2, 3], "image/png", "图").unwrap();
        let saved = images::file(&cache, &image.sha256, &image.media_type);
        std::fs::remove_file(&saved).unwrap();
        std::os::unix::fs::symlink(&secret, &saved).unwrap();
        let mut msgs = [crate::gateway::Message { role: crate::gateway::Role::User, parts: vec![Part::Image { image: images::Image { data: None, ..image.clone() } }] }];
        images::hydrate(&mut msgs, &cache);
        assert!(matches!(&msgs[0].parts[0], Part::Text { text } if text.contains("不在了")));
        // 再存同一张：换掉链接，不写进它指的文件
        images::save(&cache, vec![1, 2, 3], "image/png", "图").unwrap();
        assert!(std::fs::symlink_metadata(&saved).unwrap().is_file());
        assert_eq!(std::fs::read(&secret).unwrap(), "禁区".as_bytes());
    }

    #[test]
    fn attachment_limits_are_enforced_before_preparing_images() {
        let dir = temp_dir("attach-limits");
        let fence = Fence::new(&dir, &dir.join("data"), &dir.join("studio"));
        let path = dir.join("pic.png");
        std::fs::write(&path, "不需要真的图片").unwrap();
        let mut too_many = vec![file_ref(&path); 11];
        assert!(prepare(&fence, &dir.join("images"), &mut too_many).unwrap_err().contains("10"));
        let mut too_many = vec![file_ref(&path); 9];
        assert!(prepare(&fence, &dir.join("images"), &mut too_many).unwrap_err().contains("8"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn attachment_prepares_and_keeps_a_scaled_image() {
        // 2000×2 的纯黑 RGB PNG。
        let png = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x07\xd0\x00\x00\x00\x02\x08\x02\x00\x00\x00\x8f\x0b\xd0\x84\x00\x00\x00\x23\x49\x44\x41\x54\x78\x9c\xed\xc1\x31\x01\x00\x00\x00\xc2\xa0\xf5\x4f\x6d\x0d\x0f\xa0\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xe0\xc1\x00\x2e\xe2\x00\x01\x06\xfa\x0a\xfc\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
        let dir = temp_dir("attach-shrink");
        let path = dir.join("pic.png");
        std::fs::write(&path, png).unwrap();
        let fence = Fence::new(&dir, &dir.join("data"), &dir.join("studio"));
        let images = dir.join("chat-images");
        let mut refs = [file_ref(&path)];
        prepare(&fence, &images, &mut refs).unwrap();
        let image = refs[0].image.as_ref().unwrap();
        assert_eq!(image.media_type, "image/jpeg");
        let saved = images.join(format!("{}.jpg", image.sha256));
        let dims = std::process::Command::new("/usr/bin/sips").args(["-g", "pixelWidth"]).arg(&saved).output().unwrap();
        assert!(String::from_utf8_lossy(&dims.stdout).contains("1568"));
        std::fs::remove_file(&path).unwrap();
        assert!(saved.is_file());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn attachment_named_pasteboard_returns_file_url() {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
        use objc2_foundation::{NSString, NSURL};
        let name = NSString::from_str(&format!("pith-attach-test-{}", std::process::id()));
        let board = NSPasteboard::pasteboardWithName(&name);
        board.clearContents();
        let path = "/tmp/合成 附件.txt";
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        assert!(board.setString_forType(&url.absoluteString().unwrap(), unsafe { NSPasteboardTypeFileURL }));
        assert_eq!(pasteboard_paths(&board), vec![PathBuf::from(path)]);
        assert!(same_name("re\u{301}sume\u{301}.txt", "r\u{e9}sum\u{e9}.txt") && !same_name("a.txt", "b.txt"));
        board.clearContents();
    }
}
