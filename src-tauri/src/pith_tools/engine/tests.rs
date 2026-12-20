use super::*;
use crate::db::tests::temp_dir;
use crate::local::Mode;
use crate::pith_tools::{Client, tests::fixture};

#[test]
fn reads_and_saves_respect_real_paths_and_studio_zones() {
    let dir = temp_dir("engine-real-paths");
    let home = dir.canonicalize().unwrap();
    let root = home.join("Studio");
    for folder in ["Pith", "Zotero", "Documents/Studio"] {
        let target = home.join("actual").join(folder);
        fs::create_dir_all(&target).unwrap();
        let alias = home.join(folder);
        fs::create_dir_all(alias.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, alias).unwrap();
        let path = target.join("file.txt");
        fs::write(&path, "测试").unwrap();
        let real = path.canonicalize().unwrap();
        assert!(sealed(false, &home, &real, false).is_err());
        // 正式版：Zotero 能读不能存，正式的 Studio 就是它自己的
        assert_eq!(sealed(true, &home, &real, false).is_ok(), folder != "Pith");
        assert_eq!(sealed(true, &home, &real, true).is_ok(), folder == "Documents/Studio");
        for cloud in [false, true] {
            assert!(check_save_path(&home, &root, &target.join("new.txt"), cloud).is_err());
        }
    }
    for folder in [
        "Library",
        "Chats",
        "Notes",
        "Maps",
        "LLM",
        "CLI",
        "Skills",
        "Decks",
        "decks",
        "Projects/p/.pith",
    ] {
        for cloud in [false, true] {
            assert!(
                check_save_path(&home, &root, &root.join(folder).join("new.txt"), cloud).is_err()
            );
        }
    }
    fs::create_dir_all(root.join("Decks/汇报")).unwrap();
    std::os::unix::fs::symlink(root.join("Decks"), home.join("deck-link")).unwrap();
    for cloud in [false, true] {
        assert!(check_save_path(&home, &root, &home.join("deck-link/汇报/new.pptx"), cloud).is_err());
    }
    assert!(check_save_path(&home, &root, &root.join("Scripts/new.txt"), false).is_ok());
    assert!(check_save_path(&home, &root, &root.join("Scripts/new.txt"), true).is_err());
    for folder in ["Projects", "Sources", "Reports"] {
        assert!(check_save_path(&home, &root, &root.join(folder).join("new.txt"), true).is_ok());
    }
}

#[test]
fn resolves_studio_relative_engine_file_slots_and_save_as() {
    let (tmp, state) = fixture("engine-studio-relative", Mode::Off);
    let studio = state.studio();
    let projects = studio.projects();
    let outside = tmp.join("outside.docx");
    fs::write(&outside, "外边").unwrap();
    for name in ["a.docx", "b.docx", "base.dotx", "a.pdf", "a.xlsx", "a.txt"] {
        fs::write(projects.join(name), b"x").unwrap();
    }
    for (tool, args, expected) in [
        ("word_readback", json!({"original":"Projects/a.docx", "file":"Projects/b.docx"}), 2),
        ("word_compare", json!({"old":"Projects/a.docx", "new":"Projects/b.docx"}), 2),
        ("word_create", json!({"template":"Projects/base.dotx"}), 1),
        ("pdf_read", json!({"file":"Projects/a.pdf"}), 1),
        ("excel_read", json!({"file":"Projects/a.xlsx"}), 1),
        ("txt_edit", json!({"file":"Projects/a.txt"}), 1),
    ] {
        let mut args = args;
        let slots = engines::file_slots(tool, &mut args);
        assert_eq!(slots.len(), expected, "{tool}");
        for slot in slots {
            let raw = slot.as_str().unwrap();
            assert_eq!(file_path(&studio, raw, false).unwrap(), studio.root.join(raw));
        }
    }
    assert_eq!(file_path(&studio, "Projects/新稿.docx", true).unwrap(), projects.join("新稿.docx"));
    assert_eq!(file_path(&studio, outside.to_str().unwrap(), false).unwrap(), outside);
    std::os::unix::fs::symlink(&outside, projects.join("外链.docx")).unwrap();
    std::os::unix::fs::symlink(&*tmp, projects.join("外链目录")).unwrap();
    for path in ["../outside.docx", "Projects/../outside.docx", "Projects/外链.docx", "Projects/外链目录/outside.docx"] {
        assert!(file_path(&studio, path, false).is_err(), "{path}");
    }
    assert!(file_path(&studio, "Projects/外链目录/新稿.docx", true).is_err());
}

#[test]
fn mathpix_requires_the_callers_quote_switch() {
    let (_dir, state) = fixture("engine-mathpix-switch", Mode::Off);
    let ledger = state.paths.root.to_str();
    let Some(catalog) = engines::installed_for_tests(false, ledger.map(str::to_owned)) else {
        return;
    };
    let engine = catalog.engine.unwrap();
    for name in [engines::MATHPIX, engines::MATHPIX_QUOTE] {
        engine.set_caller("claude", name, true, ledger).unwrap();
    }
    let catalogs = Catalogs {
        real: true,
        ledger: ledger.map(str::to_owned),
        switches: None,
        cache: Mutex::default(),
    };
    let before = catalogs.load(Family::Claude).unwrap();
    let spec = before
        .tools
        .iter()
        .find(|t| t.name == engines::MATHPIX)
        .unwrap();
    let schema = listing(spec);
    for property in ["lines", "mmd_zip", SAVE_AS] {
        assert!(schema["inputSchema"]["properties"].get(property).is_some());
    }
    engine
        .set_caller("claude", engines::MATHPIX_QUOTE, false, ledger)
        .unwrap();
    let after = catalogs.get(Family::Claude).unwrap();
    assert!(!after.tools.iter().any(|t| t.name == engines::MATHPIX));
    for origin in [Origin::Local, Origin::Cloud] {
        let ctx = Ctx::outside(&state, Client::new("Claude"), origin);
        let error = catalogs
            .call(engines::MATHPIX, &json!({}), &ctx)
            .unwrap_err();
        assert!(error.contains("报价开关"));
    }
}

/// 外部各家的 web_fetch 只在本机抓：清单里没有 via、depth；via 不是 local 的不调引擎
#[test]
fn external_web_fetch_is_local_only() {
    let (_dir, state) = fixture("engine-web-fetch-local", Mode::Off);
    let ledger = state.paths.root.to_str().map(str::to_owned);
    let Some(catalog) = engines::installed_for_tests(false, ledger.clone()) else {
        return;
    };
    let engine = catalog.engine.unwrap();
    engine.set_caller("claude", "web_fetch", true, ledger.as_deref()).unwrap();
    let catalogs = Catalogs {
        real: false,
        ledger: ledger.clone(),
        switches: None,
        cache: Mutex::default(),
    };
    let loaded = catalogs.load(Family::Claude).unwrap();
    let spec = loaded
        .tools
        .iter()
        .find(|t| t.name == "web_fetch")
        .expect("外部各家有 web_fetch");
    let properties = spec.params["properties"].as_object().unwrap();
    assert!(!properties.contains_key("via"));
    assert!(!properties.contains_key("depth"));
    assert!(spec.description.contains("只在本机抓"), "{}", spec.description);
    let schema = listing(spec);
    assert!(schema["inputSchema"]["properties"].get("via").is_none());
    assert!(schema["inputSchema"]["properties"].get("depth").is_none());

    let ctx = Ctx::outside(&state, Client::new("Claude"), Origin::Local);
    for via in ["tavily", "parallel", "deepseek", "auto"] {
        let error = catalogs
            .call(
                "web_fetch",
                &json!({"url": "ftp://news.example.com/a.txt", "via": via, "depth": "advanced"}),
                &ctx,
            )
            .unwrap_err();
        assert_eq!(error, "这里只能本机抓（via: local）。", "{via}");
    }
    // via: local 照常交给引擎；depth 已拿掉，不按参数校验拒绝
    let error = catalogs
        .call(
            "web_fetch",
            &json!({"url": "ftp://news.example.com/a.txt", "via": "local", "depth": "huge"}),
            &ctx,
        )
        .unwrap_err();
    assert!(error.contains("http(s)"), "{error}");
}

#[test]
fn mathpix_attachments_are_saved_as_files() {
    let dir = temp_dir("engine-mathpix-files");
    let target = dir.join("输出");
    fs::create_dir(&target).unwrap();
    for (filename, mime_type, bytes) in [
        ("mathpix.mmd", "text/plain", &b"# Test"[..]),
        ("mathpix-lines.json", "application/json", &b"[]"[..]),
        ("mathpix-mmd.zip", "application/zip", &b"PK"[..]),
    ] {
        let path = dir.join(filename);
        fs::write(&path, bytes).unwrap();
        let attachment = Attachment {
            path,
            mime_type: mime_type.into(),
        };
        let saved = save_file(
            engines::MATHPIX,
            Some(Path::new("input.pdf")),
            &target,
            false,
            &attachment,
        )
        .unwrap();
        assert_eq!(saved.parent(), Some(target.as_path()));
        assert_eq!(saved.extension(), attachment.path.extension());
        assert_eq!(fs::read(saved).unwrap(), bytes);
    }
}

/// 清单缓存：同一秒里开关文件换了等长的内容、`engine` 换了一份，都要重读
#[test]
fn catalog_stamp_sees_same_second_switch_edits_and_a_new_engine() {
    let dir = temp_dir("engine-catalog-stamp");
    let switches = dir.join("callers.json");
    let bin = dir.join("engine");
    let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let write = |path: &Path, bytes: &[u8]| {
        fs::write(path, bytes).unwrap();
        fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
    };
    write(&switches, br#"{"a":true}"#);
    write(&bin, b"#!/bin/sh\n");
    let first = stamp(Some(&switches), Some(&bin));
    assert_eq!(first, stamp(Some(&switches), Some(&bin)));
    write(&switches, br#"{"a":false"#);
    let edited = stamp(Some(&switches), Some(&bin));
    assert_ne!(edited, first);
    // 装了新的 engine：先写临时文件再改名（换了 inode），修改时间照旧
    let fresh = dir.join("engine.new");
    write(&fresh, b"#!/bin/sh\n");
    fs::rename(&fresh, &bin).unwrap();
    assert_ne!(stamp(Some(&switches), Some(&bin)), edited);
    fs::remove_file(&bin).unwrap();
    assert_eq!(stamp(Some(&switches), Some(&bin)).engine, None);
    assert_eq!(stamp(None, None), Stamp::default());
}


#[test]
fn ppt_mcp_readback_and_check() {
    if std::env::var_os("PITH_SKIP_ENGINE_TESTS").is_some() { return; }
    let (_dir, state) = fixture("mcp-ppt", Mode::Off);
    let catalogs = Catalogs::new(&state);
    let studio = state.studio();
    let ctx = Ctx::outside(&state, Client::new("Claude"), Origin::Local);
    let c = catalogs.get(Family::Claude).unwrap();
    let pages = c.tools.iter().find(|s| s.name == "ppt_pages").unwrap();
    assert_eq!(pages.params["properties"]["limit"]["default"], 4);
    assert_eq!(pages.params["properties"]["limit"]["maximum"], 4);
    assert_eq!(pages.params["properties"]["max_side"]["maximum"], MAX_SIDE);
    let out = catalogs.call("ppt_create", &json!({"template":"Skills/pith-ppt/templates/Pith 默认.pptx","name":"汇报.pptx","pages":[{"layout":"封面","fill":[{"slot":"标题","text":"原稿"}]}],"save_as":"Projects/汇报.pptx"}), &ctx).unwrap();
    assert!(out["content"][0]["text"].as_str().unwrap().contains("汇报.pptx"));
    let args = json!({"file":"Projects/汇报.pptx","show":["check"]});
    for origin in [Origin::Local, Origin::Cloud] {
        let ctx = Ctx::outside(&state, Client::new("Claude"), origin);
        let out = catalogs.call("ppt_pages", &args, &ctx).unwrap();
        assert_eq!(out["structuredContent"]["pages_total"], 1);
        let out = catalogs.call("ppt_readback", &json!({"file":"Projects/汇报.pptx","original":"Projects/汇报.pptx"}), &ctx).unwrap();
        assert_eq!(out["structuredContent"]["same_content"], true);
        let mut create = json!({"name":"x","pages":[{"layout":"封面","fill":[{"slot":"标题","text":"x"}]}]});
        for save in ["Decks/x.pptx", studio.decks().join("x.pptx").to_str().unwrap()] {
            create["save_as"] = json!(save);
            assert!(catalogs.call("ppt_create", &create, &ctx).is_err());
        }
        assert!(!studio.decks().join("x.pptx").exists());
    }
}
