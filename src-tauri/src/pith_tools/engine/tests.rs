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
        "Projects/p/.pith",
    ] {
        for cloud in [false, true] {
            assert!(
                check_save_path(&home, &root, &root.join(folder).join("new.txt"), cloud).is_err()
            );
        }
    }
    assert!(check_save_path(&home, &root, &root.join("Scripts/new.txt"), false).is_ok());
    assert!(check_save_path(&home, &root, &root.join("Scripts/new.txt"), true).is_err());
    for folder in ["Projects", "Sources", "Reports"] {
        assert!(check_save_path(&home, &root, &root.join(folder).join("new.txt"), true).is_ok());
    }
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
        let ctx = Ctx {
            state: &state,
            client: Client::new("Claude"),
            origin,
        };
        let error = catalogs
            .call(engines::MATHPIX, &json!({}), &ctx)
            .unwrap_err();
        assert!(error.contains("报价开关"));
    }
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
