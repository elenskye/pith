use std::cell::RefCell;
use std::sync::{Arc, Barrier};
use engine_ppt::{edit, template, Limits};

use super::{draft::Target, record::{self, Pending}, *};
use crate::{db::tests::temp_dir, notes};

type TestHook = Box<dyn FnMut(&str) -> Result<(), Rejected>>;
thread_local! { static HOOK: RefCell<Option<TestHook>> = RefCell::new(None); }

pub(super) fn hook(point: &str) -> Result<(), Rejected> {
    HOOK.with(|h| match h.borrow_mut().as_mut() { Some(f) => f(point), None => Ok(()) })
}

fn with_hook<T>(callback: impl FnMut(&str) -> Result<(), Rejected> + 'static, run: impl FnOnce() -> T) -> T {
    HOOK.with(|h| *h.borrow_mut() = Some(Box::new(callback)));
    let result = run();
    HOOK.with(|h| *h.borrow_mut() = None);
    result
}

const WHO: Who<'_> = Who { client: "Claude", model: "test", merge: &[] };
const NAME: &str = "演示";
fn make(title: &str, pages: usize) -> Vec<u8> {
    let spec = serde_json::from_value(json!({"name":"测试", "pages": (0..pages).map(|i| json!({
        "layout":"仅标题", "fill":[{"slot":"标题", "text":format!("{title}{i}")}], "notes":format!("备注{i}")
    })).collect::<Vec<_>>() })).unwrap();
    edit::create(template::builtin(), &spec, &|_| Err("无图片".into()), Limits::default(), &Cancel::default()).unwrap().bytes
}

fn change(bytes: &[u8], title: &str, pages: usize) -> Vec<u8> {
    let spec = serde_json::from_value(json!({"edits": (1..=pages).flat_map(|p| [
        json!({"action":"replace_text","page":p,"expect":format!("原稿{}",p-1),"text":format!("{title}{p}")}),
        json!({"action":"set_notes","page":p,"expect":format!("备注{}",p-1),"text":format!("新备注{p}")})
    ]).collect::<Vec<_>>() })).unwrap();
    edit::edit(bytes, &spec, Limits::default(), &Cancel::default()).unwrap().bytes
}

fn create(data: &Path, studio: &Studio, deck: &str, bytes: &[u8], who: Who<'_>) -> Result<draft::Drafted, Rejected> {
    draft::write(data, studio, who, Target::Create { deck, template: "默认" }, &Cancel::default(), false, |input| {
        assert!(input.is_none()); Ok(bytes.to_vec())
    })
}

fn revise(data: &Path, studio: &Studio, file: &str, who: Who<'_>) -> Result<draft::Drafted, Rejected> {
    draft::write(data, studio, who, Target::Edit { file }, &Cancel::default(), false, |input| Ok(fs::read(input.unwrap()).unwrap()))
}

fn publish(data: &Path, studio: &Studio, reference: &str) -> Result<publish::Published, Rejected> {
    publish::run(data, studio, WHO, reference, &Cancel::default())
}

fn readback(studio: &Studio, version: Option<u64>) -> Result<readback::ReadbackOut, Rejected> {
    readback::run(studio, NAME, &readback::ReadbackArgs { version, ..Default::default() }, &Cancel::default())
}

fn setup(data: &Path) -> Studio {
    let studio = Studio::new(data.join("Studio"));
    studio.ensure().unwrap();
    studio
}

fn first(data: &Path, studio: &Studio, bytes: &[u8]) -> publish::Published {
    let draft = create(data, studio, NAME, bytes, WHO).unwrap();
    publish(data, studio, &draft.reference).unwrap()
}

#[test]
fn lifecycle_readback_and_conflict() {
    let data = temp_dir("deck-lifecycle");
    let studio = setup(&data);
    let original = make("原稿", 1);
    let v1 = first(&data, &studio, &original);
    let target = studio.root.join(&v1.reference);
    let modified = change(&original, "站主", 1);
    fs::write(&target, &modified).unwrap();
    assert!(matches!(revise(&data, &studio, &v1.reference, WHO), Err(Rejected::Edited(1))));
    assert!(readback(&studio, None).unwrap().data["next"].as_object().unwrap().is_empty());
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    assert_eq!(d.base, Some(1));
    let later = change(&original, "又改", 1);
    fs::write(&target, &later).unwrap();
    assert!(matches!(publish(&data, &studio, &d.reference), Err(Rejected::Conflict(_))));
    assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
    readback(&studio, None).unwrap();
    let discard = draft::discard(&data, &studio, WHO, &d.reference, &Cancel::default()).unwrap();
    assert!(notes::log_undo(&data, &studio, &discard).unwrap());
    assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
    draft::discard(&data, &studio, WHO, &d.reference, &Cancel::default()).unwrap();
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    let v2 = publish(&data, &studio, &d.reference).unwrap();
    assert_eq!(fs::read(&target).unwrap(), later);
    assert_eq!(fs::read(studio.decks().join(NAME).join(".pith/pristine/演示-v1.pptx")).unwrap(), original);
    assert!(notes::log_undo(&data, &studio, &v2.entry).unwrap());
    assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
    assert_eq!(publish(&data, &studio, &d.reference).unwrap().version, 3);
}

#[test]
fn targets_and_references() {
    let data = temp_dir("deck-ref");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    assert!(matches!(create(&data, &studio, "草稿-r0", &bytes, WHO), Err(Rejected::Invalid)));
    let a = create(&data, &studio, "Café", &bytes, WHO).unwrap();
    assert!(matches!(create(&data, &studio, "CAFE\u{301}", &bytes, WHO), Err(Rejected::Stale(_))));
    let b = create(&data, &studio, &a.reference, &bytes, WHO).unwrap();
    assert!(matches!(revise(&data, &studio, &a.reference, WHO), Err(Rejected::Stale(_))));
    let l = locate(&studio, "Decks/CAFE\u{301}/草稿-r2.pptx", false).unwrap().unwrap();
    assert_eq!(l.reference, b.reference);
    assert_eq!(l.kind, Kind::Draft(2));
    assert!(locate(&studio, l.path.to_str().unwrap(), false).unwrap().is_err());
    let v = publish(&data, &studio, &b.reference).unwrap();
    assert!(matches!(create(&data, &studio, "café", &bytes, WHO), Err(Rejected::Refused(_))));
    let path = studio.root.join(&v.reference);
    let alias = data.join("alias.pptx");
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    assert_eq!(locate(&studio, alias.to_str().unwrap(), false).unwrap().unwrap().reference, v.reference);
    assert_eq!(locate(&studio, path.to_str().unwrap(), false).unwrap().unwrap().kind, Kind::Version(1));
    let d = revise(&data, &studio, path.to_str().unwrap(), WHO).unwrap();
    assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Refused(_))));
    assert!(matches!(create(&data, &studio, &d.reference, &bytes, WHO), Err(Rejected::Refused(_))));
    fs::remove_file(path).unwrap();
    assert!(matches!(create(&data, &studio, "Café", &bytes, WHO), Err(Rejected::Refused(_))));
    assert!(locate(&studio, "ATT-1", false).is_none());
    assert!(locate(&studio, "Decks/Café/.pith/draft/r3.pptx", false).unwrap().is_err());
    assert!(locate(&studio, "Decks/Café/anything.pptx", false).unwrap().is_err());
}

#[test]
fn merging_and_ordered_undo() {
    let data = temp_dir("deck-merge");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let a = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let merge = Who { merge: std::slice::from_ref(&a.entry), ..WHO };
    let b = revise(&data, &studio, &a.reference, merge).unwrap();
    let c = revise(&data, &studio, &b.reference, merge).unwrap();
    assert!(!c.new_entry);
    assert_eq!(notes::log::entries(&studio).unwrap().len(), 1);
    let d = revise(&data, &studio, &c.reference, WHO).unwrap();
    assert!(notes::log_undo(&data, &studio, &a.entry).is_err());
    assert!(notes::log_undo(&data, &studio, &d.entry).unwrap());
    assert!(locate(&studio, &c.reference, false).unwrap().is_ok());
    let v = publish(&data, &studio, &c.reference).unwrap();
    assert!(notes::log_undo(&data, &studio, &a.entry).unwrap_err().contains("先撤掉"));
    let from_v = revise(&data, &studio, &v.reference, merge).unwrap();
    assert!(from_v.new_entry);
    assert!(notes::log_undo(&data, &studio, &v.entry).is_err());
    for id in [&from_v.entry, &v.entry, &a.entry] {
        assert!(notes::log_undo(&data, &studio, id).unwrap());
    }
    let new = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    assert_eq!(new.revision, 6);
    assert_eq!(publish(&data, &studio, &new.reference).unwrap().version, 2);
}

#[test]
fn manual_versions_and_office_locks() {
    let data = temp_dir("deck-manual");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v1 = first(&data, &studio, &bytes);
    let dir = studio.decks().join(NAME);
    let v5 = dir.join("演示-v5.pptx");
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    fs::write(&v5, &bytes).unwrap();
    assert!(matches!(publish(&data, &studio, &d.reference), Err(Rejected::Conflict(_))));
    draft::discard(&data, &studio, WHO, &d.reference, &Cancel::default()).unwrap();
    assert!(matches!(revise(&data, &studio, &v1.reference, WHO), Err(Rejected::Refused(_))));
    let altered = change(&bytes, "站主", 1);
    fs::write(&v5, &altered).unwrap();
    let r5 = canonical_ref(NAME, Kind::Version(5));
    assert!(matches!(revise(&data, &studio, &r5, WHO), Err(Rejected::Edited(5))));
    let lock = dir.join("~$演示-v5.pptx");
    fs::write(&lock, "").unwrap();
    assert!(matches!(revise(&data, &studio, &r5, WHO), Err(Rejected::Locked(5))));
    assert!(readback(&studio, Some(5)).unwrap().text.contains("正开着"));
    fs::remove_file(&lock).unwrap();
    let d = revise(&data, &studio, &r5, WHO).unwrap();
    fs::write(&lock, "").unwrap();
    assert!(matches!(publish(&data, &studio, &d.reference), Err(Rejected::Locked(5))));
    fs::remove_file(&lock).unwrap();
    let v6 = publish(&data, &studio, &d.reference).unwrap();
    let lock = dir.join("~$演示-v6.pptx");
    fs::write(&lock, "").unwrap();
    assert!(notes::log_undo(&data, &studio, &v6.entry).is_err());
    fs::remove_file(lock).unwrap();
    fs::write(dir.join("演示-v06.pptx"), &bytes).unwrap();
    assert!(status(&studio, NAME, &Cancel::default()).is_err());
    assert!(record::load_raw(&dir).unwrap().unwrap().get(5).unwrap().pristine_from.is_some());
}

/// 早先的记录存着旧前缀的指纹：碰到时拿留底重算，没改过的稿子不当成改过
#[test]
fn old_fingerprints_are_recomputed_from_the_pristine() {
    let data = temp_dir("deck-old-fingerprint");
    let studio = setup(&data);
    let v = first(&data, &studio, &make("原稿", 1));
    let record = studio.decks().join(NAME).join(".pith/record.json");
    let read = || serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&record).unwrap()).unwrap();
    let print = |r: &serde_json::Value| r["versions"][0]["fingerprint"].as_str().unwrap().to_owned();
    let mut old = read();
    let now = print(&old);
    assert!(now.starts_with("ppt2:"), "{now}");
    old["versions"][0]["fingerprint"] = "ppt1:旧".into();
    fs::write(&record, old.to_string()).unwrap();
    assert_eq!(readback(&studio, None).unwrap().data["same_content"], true);
    revise(&data, &studio, &v.reference, WHO).unwrap();
    assert_eq!(print(&read()), now);
}

#[test]
fn missing_pristine_corrupt_record_and_text() {
    let data = temp_dir("deck-recover");
    let studio = setup(&data);
    let dir = studio.decks().join(NAME);
    fs::create_dir(&dir).unwrap();
    let bytes = make("原稿", 1);
    fs::write(dir.join("演示-v1.pptx"), &bytes).unwrap();
    let a = revise(&data, &studio, &canonical_ref(NAME, Kind::Version(1)), WHO).unwrap();
    assert!(a.notices[0].contains("没有留底"));
    fs::write(dir.join(".pith/record.json"), "{").unwrap();
    assert!(status(&studio, NAME, &Cancel::default()).unwrap()["notices"][0].as_str().unwrap().contains("草稿记录坏了"));
    let b = revise(&data, &studio, &canonical_ref(NAME, Kind::Version(1)), WHO).unwrap();
    assert!(b.revision > a.revision);
    draft::discard(&data, &studio, WHO, &b.reference, &Cancel::default()).unwrap();
    fs::remove_file(dir.join(".pith/pristine/演示-v1.pptx")).unwrap();
    revise(&data, &studio, &canonical_ref(NAME, Kind::Version(1)), WHO).unwrap();
    assert!(dir.join(".pith/pristine/演示-v1.pptx").is_file());
    let (_, rev, a) = text::write(&data, &studio, WHO, NAME, "大纲.md", "旧", None, &Cancel::default()).unwrap();
    let (_, _, b) = text::write(&data, &studio, WHO, NAME, "大纲.md", "新", Some(&rev), &Cancel::default()).unwrap();
    assert!(notes::log_undo(&data, &studio, a.as_deref().unwrap()).is_err());
    assert!(notes::log_undo(&data, &studio, b.as_deref().unwrap()).unwrap());
    assert_eq!(fs::read_to_string(dir.join("大纲.md")).unwrap(), "旧");
    assert!(notes::log_undo(&data, &studio, a.as_deref().unwrap()).unwrap());
    assert!(!dir.join("大纲.md").exists());
    assert_eq!(list(&studio, &Cancel::default()).unwrap().len(), 1);
}

#[test]
fn races_and_commit_failure() {
    let data = temp_dir("deck-race");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v1 = first(&data, &studio, &bytes);
    let path = studio.root.join(&v1.reference);
    let changed = change(&bytes, "站主", 1);
    for point in ["after_gate", "closure"] {
        fs::write(&path, &bytes).unwrap();
        let p = path.clone();
        let changed = changed.clone();
        let c = changed.clone();
        let p2 = p.clone();
        let result = with_hook(move |at| {
            if at == point { fs::write(&p, &c).unwrap(); }
            Ok(())
        }, || draft::write(&data, &studio, WHO, Target::Edit { file: &v1.reference }, &Cancel::default(), false, |input| {
            if point == "closure" { fs::write(p2, changed).unwrap(); }
            Ok(fs::read(input.unwrap()).unwrap())
        }));
        assert!(matches!(result, Err(Rejected::Conflict(_))));
    }
    fs::write(&path, &bytes).unwrap();
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    for point in ["before_files", "before_record", "after_record", "before_log", "before_link", "after_link"] {
        let p = path.clone();
        let changed = changed.clone();
        let result = with_hook(move |at| {
            if at == point {
                if point.ends_with("link") { fs::write(&p, &changed).unwrap(); }
                else { return Err(Rejected::Failed("注入失败".into())); }
            }
            Ok(())
        }, || publish(&data, &studio, &d.reference));
        assert!(result.is_err(), "{point}");
        assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
        assert_eq!(versions(&studio.decks().join(NAME), NAME).unwrap().len(), 1);
        fs::write(&path, &bytes).unwrap();
    }
    let dir = studio.decks().join(NAME);
    let num = record::next_version(&dir, NAME, &record::load_raw(&dir).unwrap().unwrap()).unwrap();
    let occupied = dir.join(format!("{NAME}-v{num}.pptx"));
    let other = occupied.clone();
    let changed2 = changed.clone();
    assert!(with_hook(move |at| {
        if at == "before_link" { fs::write(&other, &changed2).unwrap(); } Ok(())
    }, || publish(&data, &studio, &d.reference)).is_err());
    assert_eq!(fs::read(&occupied).unwrap(), changed);
    fs::remove_file(occupied).unwrap();
    let v = publish(&data, &studio, &d.reference).unwrap();
    let out = dir.join(".pith").join(format!("out-{}", v.entry)).join(format!("{NAME}-v{}.pptx", v.version));
    let c = changed.clone();
    assert!(with_hook(move |at| {
        if at == "after_move" { fs::write(&out, &c).unwrap(); } Ok(())
    }, || notes::log_undo(&data, &studio, &v.entry)).is_err());
    assert_eq!(fs::read(studio.root.join(v.reference)).unwrap(), changed);
}

#[test]
fn pending_recovery_twice() {
    let data = temp_dir("deck-pending");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d = with_hook(|at| if at == "after_log" { Err(Rejected::Failed("崩溃".into())) } else { Ok(()) },
        || create(&data, &studio, NAME, &bytes, WHO)).unwrap();
    let dir = studio.decks().join(NAME);
    assert!(record::load_raw(&dir).unwrap().unwrap().pending.is_some());
    for _ in 0..2 { status(&studio, NAME, &Cancel::default()).unwrap(); }
    assert_eq!(notes::log::entries(&studio).unwrap().len(), 1);
    let v = with_hook(|at| if at == "after_log" { Err(Rejected::Failed("崩溃".into())) } else { Ok(()) },
        || publish(&data, &studio, &d.reference)).unwrap();
    fs::write(studio.root.join(&v.reference), change(&bytes, "站主", 1)).unwrap();
    for _ in 0..2 { status(&studio, NAME, &Cancel::default()).unwrap(); }
    assert_eq!(notes::log::entries(&studio).unwrap().len(), 2);
    assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Edited(1))));
    // 成品未落盘时恢复旧草稿；日志不追加。
    let mut next = record::load_raw(&dir).unwrap().unwrap();
    let before = next.clone();
    let entry = record::entry(&dir, NAME, "演示-v2.pptx", "publish", WHO).unwrap();
    let version = record::Version::from_bytes(2, "演示-v2.pptx", &bytes, &Cancel::default()).unwrap();
    atomic(&dir.join(".pith/pristine/演示-v2.pptx"), &bytes).unwrap();
    next.upsert(version);
    next.pending = Some(Pending { entry, before: Box::new(before), publish: Some(2), stage: None, base_sha: None });
    record::save(&dir, &next).unwrap();
    for _ in 0..2 { status(&studio, NAME, &Cancel::default()).unwrap(); }
    assert!(!dir.join(".pith/pristine/演示-v2.pptx").exists());
    assert_eq!(notes::log::entries(&studio).unwrap().len(), 2);
}

#[test]
fn concurrent_reference_and_cancelled_wait() {
    let data = temp_dir("deck-threads");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    std::thread::scope(|scope| {
        let b = barrier.clone();
        let (data, studio, reference) = (&*data, &studio, d.reference.as_str());
        let a = scope.spawn(move || draft::write(data, studio, WHO, Target::Edit { file: reference }, &Cancel::default(), false, |input| {
            b.wait();
            std::thread::sleep(Duration::from_millis(100));
            Ok(fs::read(input.unwrap()).unwrap())
        }));
        barrier.wait();
        let cancel = Cancel::default();
        let c = cancel.clone();
        let cancelled = scope.spawn(move || draft::write(data, studio, WHO, Target::Edit { file: reference }, &c, false, |_| unreachable!()));
        cancel.cancel();
        assert!(matches!(cancelled.join().unwrap(), Err(Rejected::Failed(_))));
        assert!(matches!(revise(data, studio, reference, WHO), Err(Rejected::Stale(_))));
        assert!(a.join().unwrap().is_ok());
    });
}

#[test]
fn readback_pages_interleaved() {
    let data = temp_dir("deck-pages");
    let studio = setup(&data);
    let bytes = make("原稿", 21);
    let v = first(&data, &studio, &bytes);
    let path = studio.root.join(&v.reference);
    let modified = change(&bytes, "站主", 21);
    fs::write(&path, &modified).unwrap();
    let mut out = readback::run(&studio, NAME, &readback::ReadbackArgs { limit: Some(20), ..Default::default() }, &Cancel::default()).unwrap();
    assert!(out.data["next"].as_object().unwrap().len() >= 2);
    assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Edited(_))));
    let next = out.data["next"].as_object().unwrap().values().next().unwrap().as_str().unwrap().to_owned();
    let args = readback::ReadbackArgs { limit: Some(20), after: Some(next.clone()), version: None };
    assert!(readback::read(&studio, NAME, &args, &Cancel::default(), || false).is_err());
    out = readback::run(&studio, NAME, &args, &Cancel::default()).unwrap();
    assert!(readback::run(&studio, NAME, &args, &Cancel::default()).is_err());
    assert!(readback::run(&studio, NAME, &readback::ReadbackArgs { after: Some("text:100:forged".into()), ..Default::default() }, &Cancel::default()).is_err());
    assert!(!out.data["next"].as_object().unwrap().is_empty());
    let cursor = out.data["next"].as_object().unwrap().values().next().unwrap().as_str().unwrap().to_owned();
    fs::write(&path, &bytes).unwrap();
    assert!(readback::run(&studio, NAME, &readback::ReadbackArgs { after: Some(cursor), ..Default::default() }, &Cancel::default()).is_err());
    fs::write(&path, modified).unwrap();
    out = readback(&studio, None).unwrap();
    while let Some(next) = out.data["next"].as_object().unwrap().values().next() {
        let args = readback::ReadbackArgs { after: Some(next.as_str().unwrap().into()), ..Default::default() };
        assert!(readback::read(&studio, NAME, &args, &Cancel::default(), || false).is_err());
        assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Edited(_))));
        out = readback::run(&studio, NAME, &args, &Cancel::default()).unwrap();
    }
    assert!(revise(&data, &studio, &v.reference, WHO).is_ok());
}

thread_local! { static READBACK_OVERRIDE: RefCell<Option<Value>> = const { RefCell::new(None) }; }

pub(super) fn readback_override(data: &mut Value) {
    READBACK_OVERRIDE.with(|v| {
        if let Some(fields) = v.borrow_mut().take() {
            for (key, value) in fields.as_object().unwrap() { data[key] = value.clone(); }
        }
    });
}

#[test]
fn next_type_and_incomplete() {
    let data = temp_dir("deck-incomplete");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    fs::write(studio.root.join(&v.reference), change(&bytes, "站主", 1)).unwrap();
    READBACK_OVERRIDE.with(|v| *v.borrow_mut() = Some(json!({"next": []})));
    assert!(readback(&studio, None).is_err());
    assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Edited(_))));
    READBACK_OVERRIDE.with(|v| *v.borrow_mut() = Some(json!({"next": {}, "incomplete": ["第 1 页图表未读全"]})));
    let out = readback(&studio, None).unwrap();
    assert!(out.text.starts_with("以下地方没读全，先告诉站主：第 1 页图表未读全"));
    assert!(revise(&data, &studio, &v.reference, WHO).is_ok());
}

#[test]
fn resave_and_geometry() {
    let data = temp_dir("deck-geometry");
    let studio = setup(&data);
    let spec = serde_json::from_value(json!({"name":"测试", "pages":[{"layout":"仅标题","objects":[
        {"name":"框","shape":"rect","text":"原稿","box":[10,10,20,20]}
    ]}]})).unwrap();
    let bytes = edit::create(template::builtin(), &spec, &|_| Err("无图片".into()), Limits::default(), &Cancel::default()).unwrap().bytes;
    let v = first(&data, &studio, &bytes);
    let path = studio.root.join(&v.reference);
    // 改 ZIP 注释，内容原样另存。
    let mut zip = zip::ZipWriter::new_append(std::io::Cursor::new(bytes.clone())).unwrap();
    zip.set_comment("另存").unwrap();
    let resaved = zip.finish().unwrap().into_inner();
    assert_ne!(resaved, bytes);
    fs::write(&path, &resaved).unwrap();
    let d = revise(&data, &studio, &v.reference, WHO).unwrap();
    draft::discard(&data, &studio, WHO, &d.reference, &Cancel::default()).unwrap();
    let doc = gate::document(&bytes, &Cancel::default()).unwrap();
    let id = doc.deck().pages[0].walk().find(|e| e.name == "框").unwrap().id.to_string();
    let edits = serde_json::from_value(json!({"edits":[{"action":"edit","page":1,"id":id,"expect":"框","object":{"box":[20,10,20,20]}}]})).unwrap();
    let moved = edit::change(&bytes, &edits, &|_| Err("无图片".into()), Limits::default(), &Cancel::default()).unwrap().bytes;
    fs::write(&path, moved).unwrap();
    assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Edited(1))));
}

#[test]
fn retry_round_in_reverse_disk_order() {
    use crate::project::{act, read::Files, undo::Recorder};
    let data = temp_dir("deck-undo-round");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let v = publish(&data, &studio, &d.reference).unwrap();
    let next = revise(&data, &studio, &v.reference, WHO).unwrap();
    let ids = vec![next.entry, v.entry, d.entry];
    let undone = RefCell::new(Vec::new());
    let last = || Ok(Some(act::Step { message: 1, round: None, studio: ids.clone() }));
    let undo = |id: &str| {
        notes::log_undo(&data, &studio, id)?;
        undone.borrow_mut().push(id.to_string());
        Ok(())
    };
    let files = Files::new(vec![]);
    let rec = Recorder::new(&data, "deck-round", vec![]);
    let said = act::call(&act::Act {
        files: &files, data: &data, recorder: &rec, choose: None, images: &data,
        last_step: &last, mark_undone: &|_| Ok(()), undo_change: &undo,
    }, "undo_round", &json!({}), false).unwrap();
    assert!(said.text.contains("3 步"), "{}", said.text);
    assert_eq!(*undone.borrow(), ids);
    assert!(!studio.root.join(v.reference).exists());
    assert!(record::load_raw(&studio.decks().join(NAME)).unwrap().unwrap().draft.is_none());
}

#[test]
fn pending_discard_and_text() {
    let data = temp_dir("deck-pending-text");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let dir = studio.decks().join(NAME);
    let old = record::load_raw(&dir).unwrap().unwrap();
    let entry = record::entry(&dir, NAME, "草稿-r1.pptx", "discard", WHO).unwrap();
    let mut next = old.clone();
    next.discarded.push((entry.id.clone(), next.draft.take().unwrap()));
    next.pending = Some(Pending { entry: entry.clone(), before: Box::new(old), publish: None, stage: None, base_sha: None });
    record::save(&dir, &next).unwrap();
    for _ in 0..2 { status(&studio, NAME, &Cancel::default()).unwrap(); }
    assert_eq!(notes::log::entries(&studio).unwrap().len(), 2);
    assert!(notes::log_undo(&data, &studio, &entry.id).unwrap());
    assert!(locate(&studio, &d.reference, false).unwrap().is_ok());

    for (file, applied) in [("大纲.md", false), ("设计说明.md", true)] {
        let old = record::load_raw(&dir).unwrap().unwrap();
        let mut entry = record::entry(&dir, NAME, file, "create", WHO).unwrap();
        entry.hashes.insert(entry.path.clone(), Some(crate::kb::index::sig("新")));
        let mut next = old.clone();
        next.pending = Some(Pending { entry: entry.clone(), before: Box::new(old), publish: None, stage: None, base_sha: None });
        record::save(&dir, &next).unwrap();
        if applied { fs::write(dir.join(file), "新").unwrap(); }
        for _ in 0..2 { status(&studio, NAME, &Cancel::default()).unwrap(); }
        assert_eq!(notes::log::entries(&studio).unwrap().iter().filter(|e| e.id == entry.id).count(), usize::from(applied));
        if applied { assert!(notes::log_undo(&data, &studio, &entry.id).unwrap()); }
        assert!(!dir.join(file).exists());
    }
}

#[test]
fn pending_draft_is_recovered_under_undo_lock() {
    let data = temp_dir("deck-pending-undo");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let a = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let dir = studio.decks().join(NAME);
    let old = record::load_raw(&dir).unwrap().unwrap();
    let entry = record::entry(&dir, NAME, "草稿-r2.pptx", "draft", WHO).unwrap();
    let mut next = old.clone();
    let d = next.draft.as_mut().unwrap();
    d.undo.push(d.current.clone());
    d.current.revision = 2;
    d.current.entry = entry.id.clone();
    next.revisions = 2;
    atomic(&record::draft_path(&dir, 2), &bytes).unwrap();
    next.pending = Some(Pending { entry: entry.clone(), before: Box::new(old), publish: None, stage: None, base_sha: None });
    record::save(&dir, &next).unwrap();
    assert!(notes::log_undo(&data, &studio, &a.entry).is_err());
    assert!(notes::log_undo(&data, &studio, &entry.id).unwrap());
    assert!(notes::log_undo(&data, &studio, &a.entry).unwrap());
    assert_eq!(notes::log::entries(&studio).unwrap().iter().filter(|e| e.id == entry.id).count(), 1);
}

#[test]
fn real_engine_lifecycle() {
    let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else { return; };
    let data = temp_dir("deck-engine");
    let studio = setup(&data);
    let caller = crate::engines::Caller {
        catalog: Arc::new(catalog), resolve: Box::new(|id| Ok(PathBuf::from(id))),
        key: Box::new(|_| Ok(None)), meter: None, images: data.join("images"), ledger: Some("off".into()),
    };
    let d = draft::write(&data, &studio, WHO, Target::Create { deck: NAME, template: "默认" }, &Cancel::default(), false, |_| {
        let mut out = caller.call("ppt_create", &json!({"name": "演示", "pages":[
            {"layout":"仅标题", "fill":[{"slot":"标题","text":"原稿0"}], "notes":"备注0"}
        ]}), false, &|| false, None)?;
        assert_eq!(out.outputs.len(), 1);
        out.outputs.remove(0).content.into_bytes().map_err(|e| e.to_string())
    }).unwrap();
    let v1 = publish(&data, &studio, &d.reference).unwrap();
    let path = studio.root.join(&v1.reference);
    let original = fs::read(&path).unwrap();
    fs::write(&path, change(&original, "站主", 1)).unwrap();
    assert!(matches!(revise(&data, &studio, &v1.reference, WHO), Err(Rejected::Edited(_))));
    readback(&studio, None).unwrap();
    let d = draft::write(&data, &studio, WHO, Target::Edit { file: &v1.reference }, &Cancel::default(), false, |input| {
        let mut out = caller.call("ppt_edit", &json!({"file":input.unwrap(), "edits":[
            {"action":"replace_text","page":1,"expect":"站主1","text":"Agent 改稿"}
        ]}), false, &|| false, None)?;
        assert_eq!(out.outputs.len(), 1);
        out.outputs.remove(0).content.into_bytes().map_err(|e| e.to_string())
    }).unwrap();
    let v2 = publish(&data, &studio, &d.reference).unwrap();
    assert!(notes::log_undo(&data, &studio, &v2.entry).unwrap());
    assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
}

#[test]
fn discard_retention_and_nonblocking_undo() {
    let data = temp_dir("deck-discard");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let mut ids = Vec::new();
    for _ in 0..6 {
        let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
        ids.push(draft::discard(&data, &studio, WHO, &d.reference, &Cancel::default()).unwrap());
    }
    assert!(notes::log_undo(&data, &studio, &ids[0]).unwrap_err().contains("已经清掉了"));
    let _guard = DeckGuard::take(&studio, NAME, Some(&Cancel::default())).unwrap();
    assert_eq!(notes::log_undo(&data, &studio, &ids[5]).unwrap_err(), "正在改这份稿，等一下再撤");
    drop(_guard);
    assert!(notes::log_undo(&data, &studio, &ids[5]).unwrap());
}

#[test]
fn recover_publish_before_log_and_symlink_folders() {
    let data = temp_dir("deck-pending-publish-before-log");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let dir = studio.decks().join(NAME);
    let before = record::load_raw(&dir).unwrap().unwrap();
    let mut next = before.clone();
    let mut v = record::Version::from_bytes(1, "演示-v1.pptx", &bytes, &Cancel::default()).unwrap();
    v.draft = next.draft.take();
    next.upsert(v);
    let entry = record::entry(&dir, NAME, "演示-v1.pptx", "publish", WHO).unwrap();
    let stage = super::stage(&dir.join(".pith"), &bytes, "tmp", 0o644).unwrap();
    next.pending = Some(Pending { entry: entry.clone(), before: Box::new(before), publish: Some(1),
        stage: Some(stage.file_name().unwrap().to_string_lossy().into_owned()), base_sha: None });
    atomic(&record::internal(&dir, "pristine", true).unwrap().join("演示-v1.pptx"), &bytes).unwrap();
    record::save(&dir, &next).unwrap();
    fs::hard_link(stage, dir.join("演示-v1.pptx")).unwrap();
    fs::write(dir.join("演示-v1.pptx"), change(&bytes, "站主", 1)).unwrap();
    for _ in 0..2 { status(&studio, NAME, &Cancel::default()).unwrap(); }
    assert_eq!(notes::log::entries(&studio).unwrap().iter().filter(|e| e.id == entry.id).count(), 1);
    assert!(locate(&studio, &d.reference, false).unwrap().is_err());
    assert!(matches!(revise(&data, &studio, &canonical_ref(NAME, Kind::Version(1)), WHO), Err(Rejected::Edited(1))));
    let outside = data.join("outside");
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, studio.decks().join("软链接")).unwrap();
    assert!(create(&data, &studio, "软链接", &bytes, WHO).is_err());
    assert!(fs::read_dir(outside).unwrap().next().is_none());
    let locks = studio.root.join(".pith/locks");
    let lock = locks.join(format!("deck-{}.lock", &sha(normalized("另一份").as_bytes())[..16]));
    std::os::unix::fs::symlink(data.join("外面锁"), lock).unwrap();
    assert!(create(&data, &studio, "另一份", &bytes, WHO).is_err());
}

#[test]
fn no_output_and_private_input() {
    let data = temp_dir("deck-no-output");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let input = RefCell::new(None);
    let output = draft::write(&data, &studio, WHO, Target::Edit { file: &d.reference }, &Cancel::default(), false, |path| {
        use std::os::unix::fs::PermissionsExt;
        let path = path.unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(path.extension().unwrap(), "pptx");
        input.replace(Some(path.to_owned()));
        Ok(Vec::new())
    });
    assert!(output.is_err());
    assert!(!input.into_inner().unwrap().exists());
    assert_eq!(notes::log::entries(&studio).unwrap().len(), 1);
    assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
}

#[test]
fn old_draft_lines_wait_for_later_version() {
    use std::os::unix::fs::PermissionsExt;
    let data = temp_dir("deck-old-lines");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let a = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let v1 = publish(&data, &studio, &a.reference).unwrap();
    let mode = studio.root.join(&v1.reference).metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o644);
    let b = revise(&data, &studio, &v1.reference, WHO).unwrap();
    let v2 = publish(&data, &studio, &b.reference).unwrap();
    assert!(notes::log_undo(&data, &studio, &a.entry).unwrap_err().contains("先撤掉"));
    for id in [&v2.entry, &b.entry, &v1.entry, &a.entry] {
        assert!(notes::log_undo(&data, &studio, id).unwrap());
    }
}

#[test]
fn failed_create_leaves_no_folder() {
    let data = temp_dir("deck-empty");
    let studio = setup(&data);
    let out = draft::write(&data, &studio, WHO, Target::Create { deck: NAME, template: "默认" }, &Cancel::default(), false,
        |_| Err("写错了".into()));
    assert!(out.is_err());
    assert!(!studio.decks().join(NAME).exists());
}

#[test]
fn undo_after_pristine_adoption_preserves_edited_publish() {
    let data = temp_dir("deck-adopt-undo");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    let dir = studio.decks().join(NAME);
    let target = studio.root.join(&v.reference);
    let changed = change(&bytes, "站主", 1);
    fs::write(&target, &changed).unwrap();
    fs::remove_file(dir.join(".pith/pristine/演示-v1.pptx")).unwrap();
    readback(&studio, None).unwrap();
    assert!(notes::log_undo(&data, &studio, &v.entry).is_err());
    assert_eq!(fs::read(target).unwrap(), changed);
    let rec = record::load_raw(&dir).unwrap().unwrap();
    let saved = rec.get(1).unwrap();
    assert!(saved.draft.is_some());
    assert_eq!(saved.published_sha.as_deref(), Some(sha(&bytes).as_str()));
    assert_eq!(saved.revision, Some(1));
    assert_eq!(saved.template, "默认");
    assert!(!saved.published_at.is_empty());
    // 旧记录没有交稿 SHA，收下的留底不足以证明原样。
    let mut legacy = rec;
    legacy.get_mut(1).unwrap().published_sha = None;
    record::save(&dir, &legacy).unwrap();
    assert!(notes::log_undo(&data, &studio, &v.entry).unwrap_err().contains("原样找不到了"));
}

#[test]
fn failed_publish_keeps_changed_product_and_pristine() {
    let data = temp_dir("deck-rollback-edited");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let dir = studio.decks().join(NAME);
    let target = dir.join("演示-v1.pptx");
    let changed = change(&bytes, "站主", 1);
    let (p, c) = (target.clone(), changed.clone());
    let result = with_hook(move |at| {
        if at == "after_link" { fs::write(&p, &c).unwrap(); }
        if at == "before_log" { return Err(Rejected::Failed("注入失败".into())); }
        Ok(())
    }, || publish(&data, &studio, &d.reference));
    assert!(matches!(result, Err(Rejected::Conflict(_))));
    assert_eq!(fs::read(target).unwrap(), changed);
    assert_eq!(fs::read(dir.join(".pith/pristine/演示-v1.pptx")).unwrap(), bytes);
    let rec = record::load_raw(&dir).unwrap().unwrap();
    assert!(rec.pending.is_none() && rec.get(1).is_none() && rec.draft.is_some());
    assert_eq!(status(&studio, NAME, &Cancel::default()).unwrap()["latest"]["state"], "站主改过没读回");
    assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
}

#[test]
fn interrupted_undo_restores_hidden_product() {
    let data = temp_dir("deck-interrupted-undo");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v1 = first(&data, &studio, &bytes);
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    let v2 = publish(&data, &studio, &d.reference).unwrap();
    let target = studio.root.join(&v2.reference);
    let changed = change(&bytes, "站主", 1);
    fs::write(&target, &changed).unwrap();
    assert!(with_hook(|at| if at == "after_move" { Err(Rejected::Failed("崩溃".into())) } else { Ok(()) },
        || notes::log_undo(&data, &studio, &v2.entry)).is_err());
    assert_eq!(status(&studio, NAME, &Cancel::default()).unwrap()["latest"]["version"], 2);
    assert_eq!(fs::read(target).unwrap(), changed);
    assert!(revise(&data, &studio, &v1.reference, WHO).is_err());
}

#[test]
fn recover_publish_rechecks_base_and_warns_if_product_changed() {
    for (remove_base, edit_product) in [(false, false), (false, true), (true, false), (true, true)] {
        let data = temp_dir("deck-recover-base");
        let studio = setup(&data);
        let bytes = make("原稿", 1);
        let v1 = first(&data, &studio, &bytes);
        let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
        let dir = studio.decks().join(NAME);
        let target = dir.join("演示-v2.pptx");
        let base = studio.root.join(&v1.reference);
        let changed = change(&bytes, "站主", 1);
        let (p, b, c) = (target.clone(), base.clone(), changed.clone());
        let crashed = with_hook(move |at| {
            if at == "after_link" {
                if remove_base { fs::remove_file(&b).unwrap(); }
                else { fs::write(&b, &c).unwrap(); }
                if edit_product { fs::write(&p, &c).unwrap(); }
                panic!("模拟中断");
            }
            Ok(())
        }, || std::panic::catch_unwind(|| publish(&data, &studio, &d.reference)));
        assert!(crashed.is_err());
        let result = status(&studio, NAME, &Cancel::default()).unwrap();
        if edit_product {
            assert_eq!(fs::read(&target).unwrap(), changed);
            assert!(result["notices"].to_string().contains("v2 交出去时 v1 又变过"));
            let out = readback(&studio, Some(2)).unwrap();
            assert!(out.text.contains("v2 交出去时 v1 又变过"));
            let next = revise(&data, &studio, &canonical_ref(NAME, Kind::Version(2)), WHO).unwrap();
            assert!(next.notices.iter().any(|n| n.contains("v1 又变过")));
            if !remove_base {
                readback(&studio, Some(1)).unwrap();
                assert!(!status(&studio, NAME, &Cancel::default()).unwrap()["notices"].to_string().contains("v1 又变过"));
            }
        } else {
            assert!(!target.exists());
            assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
        }
        if remove_base { assert!(!base.exists()); }
        else { assert_eq!(fs::read(base).unwrap(), changed); }
    }
}

#[test]
fn undo_two_publishes_restores_previous_draft() {
    let data = temp_dir("deck-two-publishes");
    let studio = setup(&data);
    let a = create(&data, &studio, NAME, &make("原稿", 1), WHO).unwrap();
    let b = revise(&data, &studio, &a.reference, WHO).unwrap();
    let v1 = publish(&data, &studio, &b.reference).unwrap();
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    let v2 = publish(&data, &studio, &d.reference).unwrap();
    for id in [&v2.entry, &d.entry, &v1.entry, &b.entry] {
        assert!(notes::log_undo(&data, &studio, id).unwrap());
    }
    assert!(locate(&studio, &a.reference, false).unwrap().is_ok());
    let mut d = a;
    for _ in 0..6 {
        let v = publish(&data, &studio, &d.reference).unwrap();
        d = revise(&data, &studio, &v.reference, WHO).unwrap();
    }
    let dir = studio.decks().join(NAME);
    let rec = record::load_raw(&dir).unwrap().unwrap();
    assert_eq!(rec.versions.iter().filter(|v| v.draft.is_some()).count(), 5);
    assert!(rec.versions.first().unwrap().draft.is_none());
    assert!(!record::draft_path(&dir, 1).exists());
}

#[test]
fn missing_record_keys_quarantine_drafts() {
    for key in ["versions", "retired", "revisions", "draft", "pending"] {
        let data = temp_dir("deck-missing-key");
        let studio = setup(&data);
        create(&data, &studio, NAME, &make("原稿", 1), WHO).unwrap();
        let pith = studio.decks().join(NAME).join(".pith");
        let path = pith.join("record.json");
        let mut raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        raw.as_object_mut().unwrap().remove(key);
        fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let result = status(&studio, NAME, &Cancel::default()).unwrap();
        assert!(result["notices"].to_string().contains("草稿记录坏了"), "{key}");
        assert!(fs::read_dir(&pith).unwrap().flatten().any(|e| e.path().join("r1.pptx").is_file()));
    }
}

#[test]
fn pending_log_after_partial_line_is_undoable() {
    let data = temp_dir("deck-partial-log");
    let studio = setup(&data);
    let d = with_hook(|at| if at == "after_log" { Err(Rejected::Failed("崩溃".into())) } else { Ok(()) },
        || create(&data, &studio, NAME, &make("原稿", 1), WHO)).unwrap();
    fs::write(studio.root.join(".pith/log.jsonl"), b"{\"id\":").unwrap();
    for _ in 0..2 { status(&studio, NAME, &Cancel::default()).unwrap(); }
    assert!(notes::log_undo(&data, &studio, &d.entry).unwrap());
}

#[test]
fn text_undo_rejects_later_change_even_when_original_matches() {
    let data = temp_dir("deck-text-undo-order");
    let studio = setup(&data);
    for file in ["大纲.md", "设计说明.md"] {
        let write = |s| {
            let state = status(&studio, NAME, &Cancel::default()).ok();
            let rev = state.as_ref().and_then(|v| v[file]["rev"].as_str());
            text::write(&data, &studio, WHO, NAME, file, s, rev, &Cancel::default()).unwrap().2.unwrap()
        };
        write("A");
        let first = write("B");
        let second = write("A");
        assert!(notes::log_undo(&data, &studio, &first).unwrap_err().contains("正文后来又改过。"));
        for id in [second, first] { assert!(notes::log_undo(&data, &studio, &id).unwrap()); }
        assert_eq!(fs::read_to_string(studio.decks().join(NAME).join(file)).unwrap(), "A");
    }
}

#[test]
fn normalized_greek_final_sigma_finds_latest() {
    let data = temp_dir("deck-sigma");
    let studio = setup(&data);
    let d = create(&data, &studio, "ΟΣ", &make("原稿", 1), WHO).unwrap();
    let v = publish(&data, &studio, &d.reference).unwrap();
    fs::copy(studio.root.join(&v.reference), studio.decks().join("ΟΣ/ος-v5.pptx")).unwrap();
    assert_eq!(status(&studio, "ΟΣ", &Cancel::default()).unwrap()["latest"]["version"], 5);
    assert!(revise(&data, &studio, &v.reference, WHO).is_err());
}

#[test]
fn logged_publish_stays_after_base_changes() {
    let data = temp_dir("deck-logged");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v1 = first(&data, &studio, &bytes);
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    // 日志记下了，标记没清
    let v2 = with_hook(|p| if p == "after_log" { Err(Rejected::Failed("断了".into())) } else { Ok(()) },
        || publish(&data, &studio, &d.reference)).unwrap();
    fs::write(studio.root.join(&v1.reference), change(&bytes, "后来改", 1)).unwrap();
    assert_eq!(status(&studio, NAME, &Cancel::default()).unwrap()["latest"]["version"], 2);
    assert!(studio.root.join(&v2.reference).is_file());
    assert!(notes::log_undo(&data, &studio, &v2.entry).unwrap());
}

#[test]
fn import_recovers_at_every_hook() {
    let bytes = make("原稿", 1);
    for point in ["before_files", "after_pristine", "before_record", "after_record", "before_link", "after_link", "before_log", "after_log"] {
        let data = temp_dir("deck-import-crash");
        let studio = setup(&data);
        let dir = studio.decks().join(NAME);
        let crashed = with_hook(move |at| {
            if at == point { panic!("模拟断电：{point}"); }
            Ok(())
        }, || std::panic::catch_unwind(|| publish::import(&data, &studio, WHO, NAME, &bytes, &Cancel::default())));
        assert!(crashed.is_err(), "{point}");
        let done = matches!(point, "after_link" | "before_log" | "after_log");
        let recovered = status(&studio, NAME, &Cancel::default()).unwrap();
        let saved = fs::read(dir.join(".pith/record.json")).unwrap();
        assert_eq!(status(&studio, NAME, &Cancel::default()).unwrap(), recovered, "{point}");
        assert_eq!(fs::read(dir.join(".pith/record.json")).unwrap(), saved, "{point}");
        let record = record::load_raw(&dir).unwrap().unwrap();
        assert!(record.draft.is_none() && record.pending.is_none(), "{point}");
        assert_eq!(record.versions.len(), usize::from(done), "{point}");
        assert_eq!(notes::log::entries(&studio).unwrap().len(), usize::from(done), "{point}");
        assert_eq!(list(&studio, &Cancel::default()).unwrap().len(), usize::from(done), "{point}");
        assert_eq!(fs::read_dir(dir.join(".pith")).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).count(), 0, "{point}");
        if done {
            let entry = record.get(1).unwrap().entry.as_ref().unwrap();
            assert_eq!(fs::read(dir.join("演示-v1.pptx")).unwrap(), bytes);
            assert!(publish::import(&data, &studio, WHO, NAME, &bytes, &Cancel::default()).is_err());
            assert!(notes::log_undo(&data, &studio, entry).unwrap());
            assert!(record::load_raw(&dir).unwrap().unwrap().draft.is_none());
        }
        let result = publish::import(&data, &studio, WHO, NAME, &bytes, &Cancel::default()).unwrap();
        assert_eq!(result.version, if point == "before_files" { 1 } else { 2 }, "{point}");
        assert_eq!(fs::read(studio.root.join(&result.reference)).unwrap(), bytes);
    }
}

#[test]
fn import_new_only_and_failed_import_leaves_no_folder() {
    let data = temp_dir("deck-import");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let dir = studio.decks().join(NAME);
    assert!(publish::import(&data, &studio, WHO, NAME, "坏文件".as_bytes(), &Cancel::default()).is_err());
    assert!(!dir.exists());
    for point in ["before_files", "before_record", "after_record", "before_link", "after_link", "before_log"] {
        assert!(with_hook(move |at| if at == point { Err(Rejected::Failed("注入失败".into())) } else { Ok(()) },
            || publish::import(&data, &studio, WHO, NAME, &bytes, &Cancel::default())).is_err());
        assert!(!dir.exists(), "{point}");
    }
    let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    assert!(publish::import(&data, &studio, WHO, NAME, &bytes, &Cancel::default()).is_err());
    assert!(locate(&studio, &d.reference, false).unwrap().is_ok());
    text::write(&data, &studio, WHO, "只有大纲", "大纲.md", "大纲", None, &Cancel::default()).unwrap();
    let v = publish::import(&data, &studio, WHO, "只有大纲", &bytes, &Cancel::default()).unwrap();
    assert_eq!(v.version, 1);
    assert_eq!(fs::read_to_string(studio.decks().join("只有大纲/大纲.md")).unwrap(), "大纲");
}

#[test]
fn missing_latest_uses_remaining_version() {
    let data = temp_dir("deck-missing-latest");
    let studio = setup(&data);
    let v1 = first(&data, &studio, &make("原稿", 1));
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    let v2 = publish(&data, &studio, &d.reference).unwrap();
    fs::remove_file(studio.root.join(v2.reference)).unwrap();
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    assert!(d.notices.iter().any(|n| n.contains("v2 不在了，这次照 v1 改")));
    assert_eq!(d.base, Some(1));
    assert_eq!(publish(&data, &studio, &d.reference).unwrap().version, 3);
    fs::remove_file(studio.root.join(v1.reference)).unwrap();
    fs::remove_file(studio.root.join(canonical_ref(NAME, Kind::Version(3)))).unwrap();
    assert!(matches!(revise(&data, &studio, &canonical_ref(NAME, Kind::Version(3)), WHO), Err(Rejected::Refused(_))));
}

#[test]
fn undo_rejects_replaced_version_entry() {
    let data = temp_dir("deck-replaced-entry");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    let dir = studio.decks().join(NAME);
    let mut r = record::load_raw(&dir).unwrap().unwrap();
    r.get_mut(1).unwrap().entry = Some("另一条日志".into());
    record::save(&dir, &r).unwrap();
    assert!(notes::log_undo(&data, &studio, &v.entry).unwrap_err().contains("这一版已经不是当时交的那份"));
    assert_eq!(fs::read(studio.root.join(&v.reference)).unwrap(), bytes);
    assert_eq!(fs::read(dir.join(".pith/pristine/演示-v1.pptx")).unwrap(), bytes);
}

#[test]
fn text_rev_and_write_lock() {
    let data = temp_dir("deck-rev");
    let studio = setup(&data);
    let cancel = Cancel::default();
    let dir = studio.decks().join(NAME);
    for file in ["大纲.md", "设计说明.md"] {
        let write = |text, rev| text::write(&data, &studio, WHO, NAME, file, text, rev, &cancel);
        let (_, first, _) = write("旧", None).unwrap();
        assert_eq!(first, sha("旧".as_bytes())[..12]);
        assert_eq!(status(&studio, NAME, &cancel).unwrap()[file], json!({"rev":first,"text":"旧"}));
        for rev in [None, Some("错误")] {
            assert!(matches!(write("新", rev), Err(Rejected::Conflict(m)) if m.contains(&first) && m.contains("pith_decks")));
        }
        fs::write(dir.join(file), "站主手改").unwrap();
        let now = sha("站主手改".as_bytes())[..12].to_string();
        assert!(matches!(write("新", Some(&first)), Err(Rejected::Conflict(m)) if m.contains(&now)));
        for point in ["before_record", "after_record", "before_log"] {
            let locked = notes::writing(&studio);
            let result = with_hook(move |at| {
                assert!(matches!(locked.try_lock(), Err(std::sync::TryLockError::WouldBlock)));
                if at == point { return Err(Rejected::Failed("注入失败".into())); }
                Ok(())
            }, || write("新", Some(&now)));
            assert!(result.is_err(), "{point}");
            assert_eq!(fs::read_to_string(dir.join(file)).unwrap(), "站主手改");
        }
        let (_, new, log) = write("新", Some(&now)).unwrap();
        assert!(log.is_some());
        assert_eq!(new, sha("新".as_bytes())[..12]);
        assert!(write("新", Some(&new)).unwrap().2.is_none());
        let (_, final_rev, id) = with_hook(|at| {
            if at == "after_log" { return Err(Rejected::Failed("模拟断电".into())); }
            Ok(())
        }, || write("末稿", Some(&new))).unwrap();
        assert!(record::load_raw(&dir).unwrap().unwrap().pending.is_some());
        for _ in 0..2 {
            assert_eq!(status(&studio, NAME, &cancel).unwrap()[file], json!({"rev":final_rev,"text":"末稿"}));
        }
        assert_eq!(notes::log::entries(&studio).unwrap().iter().filter(|e| Some(&e.id) == id.as_ref()).count(), 1);
    }
}

#[test]
fn rename_recovers_at_every_hook() {
    let bytes = make("原稿", 1);
    for point in ["before_rename_files", "after_rename_link", "after_rename_file", "after_rename_record", "after_rename_log"] {
        let data = temp_dir("deck-rename-crash");
        let studio = setup(&data);
        let v1 = first(&data, &studio, &bytes);
        let edited = change(&bytes, "站主", 1);
        fs::write(studio.root.join(&v1.reference), &edited).unwrap();
        readback(&studio, None).unwrap();
        let d = revise(&data, &studio, &canonical_ref(NAME, Kind::Version(1)), WHO).unwrap();
        let old = studio.decks().join(NAME);
        let dir = studio.decks().join("新稿名");
        fs::rename(&old, &dir).unwrap();
        let draft_ref = canonical_ref("新稿名", Kind::Draft(d.revision));
        assert!(matches!(locate(&studio, &draft_ref, false).unwrap(), Err(Rejected::Refused(m)) if m.contains("改过名")));
        let result = with_hook(move |at| {
            if at == point { return Err(Rejected::Failed("模拟断电".into())); }
            Ok(())
        }, || status(&studio, "新稿名", &Cancel::default()));
        assert!(result.is_err(), "{point}");
        let recovered = status(&studio, "新稿名", &Cancel::default()).unwrap();
        let saved = fs::read(dir.join(".pith/record.json")).unwrap();
        assert_eq!(status(&studio, "新稿名", &Cancel::default()).unwrap(), recovered, "{point}");
        assert_eq!(fs::read(dir.join(".pith/record.json")).unwrap(), saved, "{point}");
        assert_eq!(recovered["latest"]["state"], "读回过");
        assert_eq!(recovered["draft"]["reference"], draft_ref);
        assert_eq!(fs::read(dir.join("新稿名-v1.pptx")).unwrap(), edited);
        assert_eq!(fs::read(dir.join(".pith/pristine/新稿名-v1.pptx")).unwrap(), bytes);
        assert!(!dir.join("演示-v1.pptx").exists());
        assert!(!dir.join(".pith/pristine/演示-v1.pptx").exists());
        let logs = notes::log::entries(&studio).unwrap();
        assert_eq!(logs.iter().filter(|e| e.action == "rename" && e.round.is_none()).count(), 1);
        assert_eq!(logs.iter().filter(|e| e.id == d.entry).map(|e| e.path.as_str()).collect::<Vec<_>>(), [draft_ref.as_str()], "{point}");
        assert_eq!(logs.iter().find(|e| e.id == v1.entry).unwrap().path, "Decks/新稿名/新稿名-v1.pptx", "{point}");
        assert!(locate(&studio, &draft_ref, false).unwrap().is_ok());
        assert!(matches!(publish(&data, &studio, &draft_ref), Err(Rejected::Stale(m)) if m.contains(NAME)));
        assert_eq!(publish(&data, &studio, &draft_ref).unwrap().version, 2);
    }
}

#[test]
fn rename_preflight_and_list_isolation() {
    let data = temp_dir("deck-rename-blocked");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    first(&data, &studio, &bytes);
    let dir = studio.decks().join("新稿");
    fs::rename(studio.decks().join(NAME), &dir).unwrap();
    let lock = dir.join("~$演示-v1.pptx");
    fs::write(&lock, "").unwrap();
    assert!(matches!(status(&studio, "新稿", &Cancel::default()), Err(Rejected::Refused(m)) if m.contains("PowerPoint")));
    assert!(dir.join("演示-v1.pptx").exists());
    fs::remove_file(lock).unwrap();
    // 留底的冲突也要在移动第一份成品之前发现。
    let occupied = dir.join(".pith/pristine/新稿-v1.pptx");
    let edited = change(&bytes, "站主", 1);
    fs::write(&occupied, &edited).unwrap();
    assert!(matches!(status(&studio, "新稿", &Cancel::default()), Err(Rejected::Conflict(_))));
    assert_eq!(fs::read(&occupied).unwrap(), edited);
    assert!(dir.join("演示-v1.pptx").exists());
    assert!(dir.join(".pith/pristine/演示-v1.pptx").exists());
    fs::create_dir(studio.decks().join("空壳")).unwrap();
    create(&data, &studio, "正常稿", &bytes, WHO).unwrap();
    let items = list(&studio, &Cancel::default()).unwrap();
    assert_eq!(items.len(), 2);
    assert!(!items.iter().find(|i| i["name"] == "新稿").unwrap()["notices"].as_array().unwrap().is_empty());
    assert!(items.iter().any(|i| i["name"] == "正常稿"));
    fs::remove_file(occupied).unwrap();
    status(&studio, "新稿", &Cancel::default()).unwrap();
}

#[test]
fn rename_only_draft_and_pending_publish() {
    let data = temp_dir("deck-rename-pending");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let dir = studio.decks().join("只有草稿");
    // 旧记录没有存稿名。
    let old = studio.decks().join(NAME);
    let path = old.join(".pith/record.json");
    let mut raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    raw.as_object_mut().unwrap().remove("name");
    fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    fs::rename(&old, &dir).unwrap();
    let r = status(&studio, "只有草稿", &Cancel::default()).unwrap();
    let reference = canonical_ref("只有草稿", Kind::Draft(d.revision));
    assert_eq!(r["draft"]["reference"], reference);
    assert!(locate(&studio, &reference, false).unwrap().is_ok());
    assert!(matches!(publish(&data, &studio, &reference), Err(Rejected::Stale(m)) if m.contains(NAME)));
    let crashed = with_hook(|at| {
        if at == "after_link" { panic!("断电"); }
        Ok(())
    }, || std::panic::catch_unwind(|| publish(&data, &studio, &reference)));
    assert!(crashed.is_err());
    let new = studio.decks().join("待记日志");
    fs::rename(dir, &new).unwrap();
    let r = status(&studio, "待记日志", &Cancel::default()).unwrap();
    assert_eq!(r["latest"]["version"], 1);
    let logs = notes::log::entries(&studio).unwrap();
    let entry = logs.iter().find(|e| e.action == "publish").unwrap();
    assert_eq!(entry.path, "Decks/待记日志/待记日志-v1.pptx");
    let round = entry.round.as_ref().unwrap();
    assert_eq!(Path::new(&round.folders[0].root), new);
    assert_eq!(round.files[0].path, "待记日志-v1.pptx");
    assert!(notes::log_undo(&data, &studio, &entry.id).unwrap());
    assert!(locate(&studio, &canonical_ref("待记日志", Kind::Draft(d.revision)), false).unwrap().is_ok());
}

#[test]
fn rename_copy_and_pristine_without_record() {
    let data = temp_dir("deck-copy");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    let old = studio.decks().join(NAME);
    let dir = studio.decks().join("副本");
    fs::create_dir_all(dir.join(".pith/pristine")).unwrap();
    for file in ["演示-v1.pptx", ".pith/pristine/演示-v1.pptx", ".pith/record.json"] {
        fs::copy(old.join(file), dir.join(file)).unwrap();
    }
    // Finder 复制整个文件夹，草稿链仍能恢复。
    fs::create_dir(dir.join(".pith/draft")).unwrap();
    fs::copy(record::draft_path(&old, 1), record::draft_path(&dir, 1)).unwrap();
    assert_eq!(status(&studio, "副本", &Cancel::default()).unwrap()["latest"]["version"], 1);
    assert_eq!(fs::read(studio.root.join(v.reference)).unwrap(), bytes);
    assert_eq!(fs::read(dir.join("副本-v1.pptx")).unwrap(), bytes);
    let legacy = studio.decks().join("只有留底");
    fs::create_dir_all(legacy.join(".pith/pristine")).unwrap();
    fs::copy(old.join(".pith/pristine/演示-v1.pptx"), legacy.join(".pith/pristine/演示-v1.pptx")).unwrap();
    status(&studio, "只有留底", &Cancel::default()).unwrap();
    assert!(legacy.join(".pith/pristine/只有留底-v1.pptx").exists());
    assert_eq!(record::load_raw(&legacy).unwrap().unwrap().get(1).unwrap().file, "只有留底-v1.pptx");
}

#[test]
fn deck_index_lifecycle_without_app() {
    use crate::{AppState, graph, paths::DataPaths, studio_index, pith_tools::{self, Client, Ctx, Origin}};
    let data = temp_dir("deck-index-mcp");
    let paths = DataPaths::new(data.join("data"));
    drop(AppState::init(paths.clone()));
    let state = AppState::open_for_tools(paths).unwrap();
    let studio = state.studio();
    let data = &state.paths.root;
    let ctx = Ctx::outside(&state, Client::new("Claude-AI"), Origin::Local);
    let query = |q| state.with_db(|c| studio_index::query(c, &studio, q, 18)).unwrap();
    let graph = || state.with_db(|c| graph::build(c, &studio)).unwrap();
    let deck = "研究汇报";
    let key = "Decks/研究汇报";
    let draft = create(data, &studio, deck, &make("原稿", 1), WHO).unwrap();
    assert!(graph().node(key).is_none());
    let v1 = publish(data, &studio, &draft.reference).unwrap();
    assert_eq!(graph().node(key).unwrap().kind, "deck");
    assert_eq!(latest(&studio, key).unwrap(), Some(studio.root.join(&v1.reference)));
    let hits = query(deck);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].key.as_str(), hits[0].path.as_str(), hits[0].tool), (key, v1.reference.as_str(), "ppt_read"));
    let tool = |q: &str, limit| pith_tools::call("pith_search", &json!({"q":q,"limit":limit}), &ctx).unwrap().data;
    assert_eq!(tool(deck, 1)["hits"][0]["tool"], "ppt_read");
    assert!(pith_tools::call("pith_read", &json!({"target":v1.reference}), &ctx).unwrap_err().message.contains("ppt_read"));
    let activated = pith_tools::call("pith_activate", &json!({"q":deck}), &ctx).unwrap();
    let hits = activated.data["hits"].as_array().unwrap();
    assert_eq!(hits.iter().filter(|h| h["key"] == key).count(), 1);
    let hit = hits.iter().find(|h| h["key"] == key).unwrap();
    assert_eq!(hit["target"], v1.reference);
    assert_eq!(hit["tool"], "ppt_read");
    let d = revise(data, &studio, &v1.reference, WHO).unwrap();
    let v2 = publish(data, &studio, &d.reference).unwrap();
    assert_eq!(query(deck)[0].path, v2.reference);
    assert_eq!(latest(&studio, key).unwrap(), Some(studio.root.join(&v2.reference)));
    assert!(notes::log_undo(data, &studio, &v2.entry).unwrap());
    assert_eq!(query(deck)[0].path, v1.reference);

    let dir = studio.root.join(key);
    for v in [9, 10] {
        fs::copy(studio.root.join(&v1.reference), dir.join(format!("{deck}-v{v}.pptx"))).unwrap();
    }
    let sync = |scope: &str| {
        let _guard = notes::WriteGuard::take(&studio).unwrap();
        let c = studio_index::open(data).unwrap();
        studio_index::sync(&c, &studio, &[scope.into()], true, false).unwrap();
    };
    sync(&format!("{key}/{deck}-v10.pptx"));
    assert_eq!(query(deck)[0].path, format!("{key}/{deck}-v10.pptx"));
    assert_eq!(latest(&studio, key).unwrap(), Some(dir.join(format!("{deck}-v10.pptx"))));
    fs::remove_file(dir.join(format!("{deck}-v10.pptx"))).unwrap();
    sync(&format!("{key}/{deck}-v10.pptx"));
    assert_eq!(query(deck)[0].path, format!("{key}/{deck}-v9.pptx"));
    assert_eq!(latest(&studio, key).unwrap(), Some(dir.join(format!("{deck}-v9.pptx"))));
    let edited = change(&fs::read(studio.root.join(&v1.reference)).unwrap(), "站主改稿", 1);
    fs::write(dir.join(format!("{deck}-v9.pptx")), &edited).unwrap();
    sync(&format!("{key}/{deck}-v9.pptx"));
    let new = "Decks/新的汇报";
    fs::rename(&dir, studio.root.join(new)).unwrap();
    recover(&studio, "Decks");
    sync("Decks");
    assert!(graph().node(key).is_none());
    assert!(graph().node(new).is_some());
    assert_eq!(latest(&studio, new).unwrap(), Some(studio.root.join(format!("{new}/新的汇报-v9.pptx"))));
    assert!(query(deck).is_empty());
    assert_eq!(query("新的汇报").len(), 1);
    let md = studio.root.join(format!("{new}/设计说明.md"));
    fs::write(&md, "站主写的设计").unwrap();
    sync(&format!("{new}/设计说明.md"));
    fs::remove_file(md).unwrap();
    sync(&format!("{new}/设计说明.md"));
    fs::remove_dir_all(studio.root.join(new)).unwrap();
    sync("Decks");
    assert!(graph().node(new).is_none());
    assert!(latest(&studio, new).unwrap().is_none());
    let external: Vec<_> = notes::log::entries(&studio).unwrap().into_iter().filter(|e| e.kind == "deck" && e.action == "external").collect();
    assert_eq!(external.len(), 2);
    assert!(external.iter().all(|e| e.path.ends_with("设计说明.md")));
    assert!(external[1].deleted);
}

#[test]
fn startup_recovers_interrupted_publish_before_indexing() {
    let data = temp_dir("deck-startup-index");
    let studio = setup(&data);
    let draft = create(&data, &studio, NAME, &make("原稿", 1), WHO).unwrap();
    let crashed = with_hook(|at| {
        if at == "after_link" { panic!("断电"); }
        Ok(())
    }, || std::panic::catch_unwind(|| publish(&data, &studio, &draft.reference)));
    assert!(crashed.is_err());
    let dir = studio.decks().join(NAME);
    assert!(record::load_raw(&dir).unwrap().unwrap().pending.is_some());
    // 启动扫描先恢复稿件，再拿 Studio 写锁。
    recover(&studio, "Decks");
    let c = crate::studio_index::open(&data).unwrap();
    {
        let _guard = notes::WriteGuard::take(&studio).unwrap();
        crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, true).unwrap();
    }
    assert!(record::load_raw(&dir).unwrap().unwrap().pending.is_none());
    assert_eq!(crate::studio_index::query(&c, &studio, NAME, 18).unwrap()[0].path, canonical_ref(NAME, Kind::Version(1)));
    let record_path = dir.join(".pith/record.json");
    let before = fs::metadata(&record_path).unwrap().modified().unwrap();
    recover(&studio, "Decks");
    assert_eq!(fs::metadata(&record_path).unwrap().modified().unwrap(), before);
}

#[test]
fn finder_rename_is_logged_once() {
    let data = temp_dir("deck-rename-log");
    let mut studio = setup(&data);
    studio.data = Some(data.to_path_buf());
    let c = crate::studio_index::open(&data).unwrap();
    first(&data, &studio, &make("原稿", 1));
    let old = studio.decks().join(NAME);
    fs::write(old.join("大纲.md"), "# 大纲\n\n讲三点\n").unwrap();
    let scan = || {
        recover(&studio, "Decks");
        let _guard = notes::WriteGuard::take(&studio).unwrap();
        crate::studio_index::sync(&c, &studio, &["Decks".into()], true, false).unwrap();
    };
    scan();
    let before = notes::log::entries(&studio).unwrap().len();
    let dir = studio.decks().join("新稿名");
    fs::rename(&old, &dir).unwrap();
    scan();
    scan();
    let added: Vec<_> = notes::log::entries(&studio).unwrap().into_iter().map(|e| (e.action, e.path)).collect();
    assert_eq!(added.len(), before + 1, "{added:?}");
    assert_eq!(added.iter().filter(|(a, _)| a == "rename").count(), 1);
    // 字真的变了照旧记（改名前那条跟到新名下）
    let external = || notes::log::entries(&studio).unwrap().into_iter().filter(|e| e.action == "external" && e.path == "Decks/新稿名/大纲.md").count();
    assert_eq!(external(), 1);
    fs::write(dir.join("大纲.md"), "# 大纲\n\n讲四点\n").unwrap();
    scan();
    assert_eq!(external(), 2);
}

#[test]
fn renamed_deck_keeps_old_log_entries() {
    let data = temp_dir("deck-rename-follow");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let d1 = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let v1 = publish(&data, &studio, &d1.reference).unwrap();
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    let (_, _, outline) = text::write(&data, &studio, WHO, NAME, "大纲.md", "讲三点", None, &Cancel::default()).unwrap();
    let outline = outline.unwrap();
    let dir = studio.decks().join("新稿名");
    fs::rename(studio.decks().join(NAME), &dir).unwrap();
    status(&studio, "新稿名", &Cancel::default()).unwrap();
    let logs = notes::log::entries(&studio).unwrap();
    let by_id = |id: &str| logs.iter().find(|e| e.id == id).unwrap().clone();
    let published = by_id(&v1.entry);
    assert_eq!((published.path.as_str(), published.title.as_str()), ("Decks/新稿名/新稿名-v1.pptx", "新稿名"));
    let round = published.round.as_ref().unwrap();
    assert_eq!((Path::new(&round.folders[0].root), round.files[0].path.as_str()), (dir.as_path(), "新稿名-v1.pptx"));
    assert_eq!(by_id(&d.entry).path, format!("Decks/新稿名/草稿-r{}.pptx", d.revision));
    let written = by_id(&outline);
    assert_eq!(written.path, "Decks/新稿名/大纲.md");
    assert!(written.hashes.contains_key("Decks/新稿名/大纲.md"));
    let rows = notes::log_list(&studio, 50).unwrap();
    assert!(rows.iter().filter(|r| r.entry.kind == "deck").all(|r| r.entry.path.starts_with("Decks/新稿名")), "日志页显示新名");
    let rename = logs.iter().find(|e| e.action == "rename").unwrap();
    assert_eq!(rename.note.as_deref(), Some(NAME));
    assert!(notes::log_undo(&data, &studio, &rename.id).is_err(), "改名自己不能撤");
    // 撤交稿照原规矩：草稿还在 v1 上就先撤草稿
    assert!(notes::log_undo(&data, &studio, &v1.entry).unwrap_err().contains("先撤草稿"));
    assert!(notes::log_undo(&data, &studio, &outline).unwrap());
    assert!(!dir.join("大纲.md").exists());
    assert!(notes::log_undo(&data, &studio, &d.entry).unwrap());
    assert!(status(&studio, "新稿名", &Cancel::default()).unwrap()["draft"].is_null());
    assert!(notes::log_undo(&data, &studio, &v1.entry).unwrap());
    assert!(!dir.join("新稿名-v1.pptx").exists());
    let undo = notes::log::entries(&studio).unwrap().into_iter().rev().find(|e| e.action == "undo").unwrap();
    assert_eq!(undo.path, "Decks/新稿名/新稿名-v1.pptx");
}

#[test]
fn renamed_logs_follow_only_the_renamed_deck() {
    let data = temp_dir("deck-rename-same-name");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v1 = first(&data, &studio, &bytes);
    let old = revise(&data, &studio, &v1.reference, WHO).unwrap();
    fs::rename(studio.decks().join(NAME), studio.decks().join("乙")).unwrap();
    status(&studio, "乙", &Cancel::default()).unwrap();
    // 同名新稿
    let new = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let path = |id: &str| notes::log::entries(&studio).unwrap().into_iter().find(|e| e.id == id).unwrap().path;
    assert_eq!(path(&old.entry), format!("Decks/乙/草稿-r{}.pptx", old.revision));
    assert_eq!(path(&new.entry), format!("Decks/{NAME}/草稿-r{}.pptx", new.revision));
    // 再改两次名：旧稿 乙→丙，新稿 演示→丁，各跟各的
    fs::rename(studio.decks().join("乙"), studio.decks().join("丙")).unwrap();
    status(&studio, "丙", &Cancel::default()).unwrap();
    fs::rename(studio.decks().join(NAME), studio.decks().join("丁")).unwrap();
    status(&studio, "丁", &Cancel::default()).unwrap();
    assert_eq!(path(&old.entry), format!("Decks/丙/草稿-r{}.pptx", old.revision));
    assert_eq!(path(&v1.entry), "Decks/丙/丙-v1.pptx");
    assert_eq!(path(&new.entry), format!("Decks/丁/草稿-r{}.pptx", new.revision));
    assert!(notes::log_undo(&data, &studio, &old.entry).unwrap());
    assert!(status(&studio, "丙", &Cancel::default()).unwrap()["draft"].is_null());
    assert!(!status(&studio, "丁", &Cancel::default()).unwrap()["draft"].is_null());
    assert!(notes::log_undo(&data, &studio, &v1.entry).unwrap());
    assert!(!studio.decks().join("丙/丙-v1.pptx").exists());
    assert!(notes::log_undo(&data, &studio, &new.entry).unwrap());
    assert!(status(&studio, "丁", &Cancel::default()).unwrap()["draft"].is_null());
}

#[test]
fn renamed_deck_keeps_its_edit_count() {
    let data = temp_dir("deck-rename-edits");
    let studio = setup(&data);
    let c = crate::db::tests::memory_db();
    let bytes = make("原稿", 1);
    first(&data, &studio, &bytes);
    text::write(&data, &studio, WHO, NAME, "大纲.md", "讲三点", None, &Cancel::default()).unwrap();
    let edits = |key: &str| {
        crate::studio_index::sync(&c, &studio, &["Decks".into()], false, false).unwrap();
        crate::graph::build(&c, &studio).unwrap().node(key).map(|n| n.edits)
    };
    assert_eq!(edits(&format!("Decks/{NAME}")), Some(3));
    fs::rename(studio.decks().join(NAME), studio.decks().join("新稿名")).unwrap();
    status(&studio, "新稿名", &Cancel::default()).unwrap();
    text::write(&data, &studio, WHO, "新稿名", "设计说明.md", "母版", None, &Cancel::default()).unwrap();
    assert_eq!(edits("Decks/新稿名"), Some(4));
    assert_eq!(edits(&format!("Decks/{NAME}")), None);
}

#[test]
fn rename_interrupted_then_renamed_again() {
    for name in ["第三稿", NAME] {
        let data = temp_dir("deck-rename-again");
        let studio = setup(&data);
        let bytes = make("原稿", 1);
        let v1 = first(&data, &studio, &bytes);
        let middle = studio.decks().join("中间稿");
        fs::rename(studio.decks().join(NAME), &middle).unwrap();
        assert!(with_hook(|at| {
            if at == "after_rename_file" { return Err(Rejected::Failed("断电".into())); }
            Ok(())
        }, || status(&studio, "中间稿", &Cancel::default())).is_err());
        let dir = studio.decks().join(name);
        fs::rename(middle, &dir).unwrap();
        assert_eq!(status(&studio, name, &Cancel::default()).unwrap()["latest"]["version"], 1);
        for parent in [dir.clone(), dir.join(".pith/pristine")] {
            assert_eq!(fs::read(parent.join(format!("{name}-v1.pptx"))).unwrap(), bytes);
        }
        let logs = notes::log::entries(&studio).unwrap();
        assert_eq!(logs.iter().find(|e| e.id == v1.entry).unwrap().path, format!("Decks/{name}/{name}-v1.pptx"));
        assert_eq!(logs.iter().filter(|e| e.action == "rename").count(), 2);
        assert!(notes::log_undo(&data, &studio, &v1.entry).unwrap());
        assert!(!dir.join(format!("{name}-v1.pptx")).exists());
    }
}

#[test]
fn equivalent_version_filename_keeps_original() {
    let data = temp_dir("deck-equivalent-version");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    let dir = studio.decks().join(NAME);
    let target = dir.join("演示-v01.pptx");
    fs::rename(studio.root.join(&v.reference), &target).unwrap();
    let edited = change(&bytes, "站主", 1);
    fs::write(&target, &edited).unwrap();
    assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Edited(1))));
    assert_eq!(readback(&studio, None).unwrap().data["same_content"], false);
    assert!(notes::log_undo(&data, &studio, &v.entry).is_err());
    assert_eq!(fs::read(&target).unwrap(), edited);
    assert_eq!(fs::read(dir.join(".pith/pristine/演示-v1.pptx")).unwrap(), bytes);
    fs::remove_file(&target).unwrap();
    assert!(notes::log_undo(&data, &studio, &v.entry).is_err());
    assert_eq!(fs::read(dir.join(".pith/pristine/演示-v1.pptx")).unwrap(), bytes);
    fs::write(&target, &bytes).unwrap();
    assert!(notes::log_undo(&data, &studio, &v.entry).unwrap());
    assert!(!target.exists());
}

#[test]
fn undo_requires_publish_entry() {
    let data = temp_dir("deck-missing-entry");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    let dir = studio.decks().join(NAME);
    let mut r = record::load_raw(&dir).unwrap().unwrap();
    r.get_mut(1).unwrap().entry = None;
    record::save(&dir, &r).unwrap();
    let saved = fs::read(dir.join(".pith/record.json")).unwrap();
    assert!(notes::log_undo(&data, &studio, &v.entry).is_err());
    assert_eq!(fs::read(dir.join(".pith/record.json")).unwrap(), saved);
    assert_eq!(fs::read(studio.root.join(v.reference)).unwrap(), bytes);
    assert_eq!(fs::read(dir.join(".pith/pristine/演示-v1.pptx")).unwrap(), bytes);
}

#[test]
fn office_prefix_is_not_a_deck_name() {
    let data = temp_dir("deck-office-prefix");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    assert!(create(&data, &studio, "~$稿", &bytes, WHO).is_err());
    first(&data, &studio, &bytes);
    let dir = studio.decks().join("~$稿");
    fs::rename(studio.decks().join(NAME), &dir).unwrap();
    let saved = fs::read(dir.join(".pith/record.json")).unwrap();
    recover(&studio, "Decks");
    assert_eq!(fs::read(dir.join(".pith/record.json")).unwrap(), saved);
    assert_eq!(fs::read(dir.join("演示-v1.pptx")).unwrap(), bytes);
    assert!(!list(&studio, &Cancel::default()).unwrap()[0]["notices"].as_array().unwrap().is_empty());
}

#[test]
fn rename_accepts_late_product_and_waits_for_record() {
    let data = temp_dir("deck-late-copy");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    first(&data, &studio, &bytes);
    let dir = studio.decks().join("新稿");
    fs::rename(studio.decks().join(NAME), &dir).unwrap();
    fs::remove_file(dir.join("演示-v1.pptx")).unwrap();
    status(&studio, "新稿", &Cancel::default()).unwrap();
    fs::write(dir.join("演示-v1.pptx"), &bytes).unwrap();
    recover(&studio, "Decks");
    assert_eq!(fs::read(dir.join("新稿-v1.pptx")).unwrap(), bytes);
    let draft = create(&data, &studio, "复制", &bytes, WHO).unwrap();
    let copy = studio.decks().join("复制");
    let record = fs::read(copy.join(".pith/record.json")).unwrap();
    fs::remove_file(copy.join(".pith/record.json")).unwrap();
    recover(&studio, "Decks");
    assert!(!copy.join(".pith/record.json").exists());
    fs::write(copy.join(".pith/record.json"), record).unwrap();
    assert!(locate(&studio, &draft.reference, false).unwrap().is_ok());
}

#[test]
fn preview_preserves_existing_empty_directories() {
    let data = temp_dir("deck-empty-owned");
    let studio = setup(&data);
    let dir = studio.decks().join(NAME).join(".pith/draft");
    fs::create_dir_all(&dir).unwrap();
    assert!(draft::write(&data, &studio, WHO, Target::Create { deck: NAME, template: "" },
        &Cancel::default(), true, |_| Ok(Vec::new())).is_err());
    assert!(dir.is_dir());
}

#[test]
fn newer_version_conflict_names_latest() {
    let data = temp_dir("deck-newer-conflict");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    let d = revise(&data, &studio, &v.reference, WHO).unwrap();
    fs::write(studio.decks().join(NAME).join("演示-v2.pptx"), bytes).unwrap();
    let err = publish(&data, &studio, &d.reference).unwrap_err().to_string();
    assert!(err.contains("最新") && err.contains("v2"), "{err}");
    let err = revise(&data, &studio, &d.reference, WHO).unwrap_err().to_string();
    assert!(err.contains("草稿 r2") && err.contains("最新是 v2"), "{err}");
}

#[test]
fn mcp_recovers_and_indexes_without_watcher() {
    use crate::{AppState, paths::DataPaths, pith_tools::{Client, Origin, engine::Catalogs, mcp}};
    let dir = temp_dir("deck-mcp-recover");
    let paths = DataPaths::new(dir.join("data"));
    drop(AppState::init(paths.clone()));
    let state = AppState::open_for_tools(paths).unwrap();
    let studio = state.studio();
    first(&state.paths.root, &studio, &make("原稿", 1));
    fs::rename(studio.decks().join(NAME), studio.decks().join("新题名")).unwrap();
    let catalogs = Catalogs::new(&state);
    let call = |name, args| {
        let mut client = Client::new("Claude-AI");
        mcp::request(&state, &catalogs, Origin::Local, &mut client, "tools/call",
            &json!({"name":name,"arguments":args}), None, None).unwrap()
    };
    assert_eq!(call("pith_decks", json!({"deck":"新题名"}))["isError"], false);
    let hits = call("pith_search", json!({"q":"新题名","kinds":["deck"]}));
    assert_eq!(hits["structuredContent"]["hits"][0]["path"], "Decks/新题名/新题名-v1.pptx", "{hits}");
    assert_eq!(call("pith_search", json!({"q":NAME,"kinds":["deck"]}))["structuredContent"]["hits"], json!([]));
    let mut previous = "新题名";
    for (next, tool, args) in [
        ("读引用", "ppt_read", json!({"file":"Decks/读引用/读引用-v1.pptx","pages":"1"})),
        ("写正文", "pith_deck_write", json!({"deck":"写正文","file":"大纲.md","markdown":"大纲","model":"test"})),
        ("读回", "pith_deck_readback", json!({"deck":"读回"})),
        ("起草", "ppt_edit", json!({"file":"Decks/起草/起草-v1.pptx","edits":[{"action":"replace_text","expect":"原稿0","text":"改稿"}]})),
        ("交稿", "pith_deck_publish", json!({"draft":"Decks/交稿/草稿-r2.pptx","model":"test"})),
    ] {
        fs::rename(studio.decks().join(previous), studio.decks().join(next)).unwrap();
        let result = if tool == "pith_deck_publish" {
            let rejected = call(tool, args.clone());
            assert_eq!(rejected["isError"], true, "{rejected}");
            assert!(rejected.to_string().contains("原来叫 起草"), "{rejected}");
            call(tool, args)
        } else { call(tool, args) };
        assert_eq!(result["isError"], false, "{tool}: {result}");
        let hits = call("pith_search", json!({"q":next,"kinds":["deck"]}));
        assert_eq!(hits["structuredContent"]["hits"][0]["key"], format!("Decks/{next}"), "{hits}");
        assert_eq!(call("pith_search", json!({"q":previous,"kinds":["deck"]}))["structuredContent"]["hits"], json!([]));
        previous = next;
    }
    let draft = create(&state.paths.root, &studio, "断电交稿", &make("原稿", 1), WHO).unwrap();
    let result = with_hook(|at| {
        if at == "after_log" { return Err(Rejected::Failed("断电".into())); }
        Ok(())
    }, || publish(&state.paths.root, &studio, &draft.reference)).unwrap();
    let status = call("pith_decks", json!({"deck":"断电交稿"}));
    assert_eq!(status["structuredContent"]["latest"]["version"], 1, "{status}");
    let hits = call("pith_search", json!({"q":"断电交稿","kinds":["deck"]}));
    assert_eq!(hits["structuredContent"]["hits"][0]["path"], result.reference, "{hits}");
}

#[test]
fn latest_reports_duplicate_versions_even_with_markdown() {
    let data = temp_dir("deck-latest-conflict");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    first(&data, &studio, &bytes);
    let dir = studio.decks().join(NAME);
    fs::write(dir.join("大纲.md"), "大纲").unwrap();
    fs::write(dir.join("演示-v01.pptx"), bytes).unwrap();
    assert!(latest(&studio, NAME).unwrap_err().to_string().contains("多个 v1"));
}

#[test]
fn commit_logs_only_other_external_text_changes() {
    let data = temp_dir("deck-external");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    let (_, _, _) = text::write(&data, &studio, WHO, NAME, "大纲.md", "原大纲", None, &Cancel::default()).unwrap();
    let dir = studio.decks().join(NAME);
    fs::write(dir.join("大纲.md"), "站主大纲").unwrap();
    revise(&data, &studio, &v.reference, WHO).unwrap();
    let (_, _, _) = text::write(&data, &studio, WHO, NAME, "设计说明.md", "模型说明", None, &Cancel::default()).unwrap();
    let c = crate::studio_index::open(&data).unwrap();
    let scan = || crate::studio_index::sync(&c, &studio, &["Decks".into()], true, false).unwrap();
    scan();
    let other = studio.decks().join("独立稿");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("大纲.md"), "站主大纲").unwrap();
    scan();
    fs::remove_file(other.join("大纲.md")).unwrap();
    scan();
    let entries = notes::log::entries(&studio).unwrap();
    let external: Vec<_> = entries.iter().filter(|e| e.action == "external").map(|e| (e.path.as_str(), e.deleted)).collect();
    assert_eq!(external, [("Decks/演示/大纲.md", false), ("Decks/独立稿/大纲.md", false), ("Decks/独立稿/大纲.md", true)]);
}

#[test]
fn interrupted_publish_undo_finishes_on_retry() {
    let data = temp_dir("deck-undo-resume");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let v = first(&data, &studio, &bytes);
    let dir = studio.decks().join(NAME);
    assert!(with_hook(|at| if at == "after_undo_save" { Err(Rejected::Failed("崩溃".into())) } else { Ok(()) },
        || notes::log_undo(&data, &studio, &v.entry)).is_err());
    assert!(!dir.join("演示-v1.pptx").exists());
    assert!(notes::log_undo(&data, &studio, &v.entry).unwrap());
    assert!(!dir.join(format!(".pith/out-{}", v.entry)).exists());
    assert!(!notes::log_undo(&data, &studio, &v.entry).unwrap());
}

#[test]
fn finder_replacement_during_write_keeps_both_drafts() {
    for point in ["engine_running", "before_files", "before_record", "after_record", "before_log",
        "publish_before_files", "publish_after_pristine", "publish_before_record", "publish_after_record",
        "publish_before_link", "publish_after_link", "publish_before_log", "discard_before_record", "discard_before_log"]
    {
        let data = temp_dir("deck-swap-in-flight");
        let studio = setup(&data);
        let a_bytes = make("甲", 1);
        let b_bytes = make("乙", 1);
        let a = create(&data, &studio, "A", &a_bytes, WHO).unwrap();
        let b = create(&data, &studio, "B", &b_bytes, WHO).unwrap();
        let root = studio.decks();
        let saved_b = fs::read(root.join("B/.pith/record.json")).unwrap();
        let logs = notes::log::entries(&studio).unwrap().len();
        let swap = root.clone();
        let at_point = point.strip_prefix("discard_").or_else(|| point.strip_prefix("publish_")).unwrap_or(point);
        let result = with_hook(move |at| {
            if at == at_point {
                fs::rename(swap.join("A"), swap.join("C")).unwrap();
                fs::rename(swap.join("B"), swap.join("A")).unwrap();
            }
            Ok(())
        }, || {
            if point.starts_with("discard_") {
                draft::discard(&data, &studio, WHO, &a.reference, &Cancel::default()).map(|_| ())
            } else if point.starts_with("publish_") {
                publish(&data, &studio, &a.reference).map(|_| ())
            } else {
                draft::write(&data, &studio, WHO, Target::Edit { file: &a.reference }, &Cancel::default(), false, |input| {
                    let bytes = fs::read(input.unwrap()).unwrap();
                    hook("engine_running").map_err(|e| e.to_string())?;
                    Ok(bytes)
                }).map(|_| ())
            }
        });
        assert!(matches!(result, Err(Rejected::Conflict(_))), "{point}: {result:?}");
        assert_eq!(fs::read(root.join("A/.pith/record.json")).unwrap(), saved_b, "{point}");
        assert_eq!(fs::read(record::draft_path(&root.join("A"), b.revision)).unwrap(), b_bytes);
        let moved = root.join("C");
        let rec = record::load_raw(&moved).unwrap().unwrap();
        assert!(rec.pending.is_none(), "{point}");
        assert_eq!(rec.draft.unwrap().current.revision, a.revision, "{point}");
        assert_eq!(fs::read(record::draft_path(&moved, a.revision)).unwrap(), a_bytes);
        assert_eq!(fs::read_dir(moved.join(".pith/draft")).unwrap().count(), 1, "{point}");
        assert!(versions(&moved, "A").unwrap().is_empty(), "{point}");
        assert!(versions(&moved.join(".pith/pristine"), "A").unwrap().is_empty(), "{point}");
        assert!(fs::read_dir(moved.join(".pith")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")), "{point}");
        assert_eq!(notes::log::entries(&studio).unwrap().len(), logs, "{point}");
    }
}

#[test]
fn renamed_draft_reference_requires_one_confirmation() {
    for action in ["publish", "discard", "edit", "create"] {
        let data = temp_dir("deck-renamed-reference");
        let studio = setup(&data);
        let bytes = make("原稿", 1);
        let old = create(&data, &studio, "A", &bytes, WHO).unwrap();
        let b = create(&data, &studio, "B", &bytes, WHO).unwrap();
        assert_eq!(old.revision, b.revision);
        fs::rename(studio.decks().join("A"), studio.decks().join("C")).unwrap();
        fs::rename(studio.decks().join("B"), studio.decks().join("A")).unwrap();
        assert!(locate(&studio, &old.reference, true).unwrap().is_ok());
        assert!(matches!(draft::write(&data, &studio, WHO, Target::Edit { file: &old.reference },
            &Cancel::default(), true, |_| Ok(Vec::new())), Err(Rejected::NoOutput)));
        let run = || match action {
            "publish" => publish(&data, &studio, &old.reference).map(|_| ()),
            "discard" => draft::discard(&data, &studio, WHO, &old.reference, &Cancel::default()).map(|_| ()),
            "edit" => revise(&data, &studio, &old.reference, WHO).map(|_| ()),
            _ => create(&data, &studio, &old.reference, &bytes, WHO).map(|_| ()),
        };
        let err = run().unwrap_err().to_string();
        assert!(err.contains("原来叫 B") && err.contains(&old.reference) && err.contains("无底稿"), "{err}");
        assert!(locate(&studio, &old.reference, false).unwrap().is_ok());
        run().unwrap();
        let normal = create(&data, &studio, "普通稿", &bytes, WHO).unwrap();
        // 旧格式没有发出引用时的稿名，原名仍可直接操作。
        let normal_dir = studio.decks().join("普通稿");
        let mut legacy = record::load_raw(&normal_dir).unwrap().unwrap();
        legacy.draft.as_mut().unwrap().current.issued_name = None;
        record::save(&normal_dir, &legacy).unwrap();
        publish(&data, &studio, &normal.reference).unwrap();
    }
}

#[test]
fn recover_unlinked_publish_rejects_foreign_product() {
    for same_bytes in [false, true] {
        let data = temp_dir("deck-recover-foreign");
        let studio = setup(&data);
        let bytes = make("原稿", 1);
        let v1 = first(&data, &studio, &bytes);
        let draft = revise(&data, &studio, &v1.reference, WHO).unwrap();
        let dir = studio.decks().join(NAME);
        let logs = notes::log::entries(&studio).unwrap().len();
        let crashed = with_hook(|at| {
            if at == "after_record" { panic!("断电，尚未落成品"); }
            Ok(())
        }, || std::panic::catch_unwind(|| publish(&data, &studio, &draft.reference)));
        assert!(crashed.is_err());
        let foreign = if same_bytes { bytes.clone() } else { change(&bytes, "站主另存", 1) };
        let target = dir.join("演示-v2.pptx");
        fs::write(&target, &foreign).unwrap();
        let recovery = status(&studio, NAME, &Cancel::default());
        assert_eq!(fs::read(&target).unwrap(), foreign);
        let record = record::load_raw(&dir).unwrap().unwrap();
        assert!(record.pending.is_none());
        if same_bytes {
            recovery.unwrap();
            assert!(record.get(2).is_some() && record.draft.is_none());
            assert_eq!(notes::log::entries(&studio).unwrap().len(), logs + 1);
        } else {
            assert!(matches!(recovery, Err(Rejected::Conflict(m)) if m.contains("外来的 v2")));
            assert!(record.get(2).is_none());
            assert_eq!(record.draft.unwrap().current.revision, draft.revision);
            assert!(locate(&studio, &draft.reference, false).unwrap().is_ok());
            assert_eq!(notes::log::entries(&studio).unwrap().len(), logs);
        }
        assert_eq!(status(&studio, NAME, &Cancel::default()).unwrap()["latest"]["version"], 2);
    }
}

#[test]
fn late_unregistered_version_after_rename_blocks_old_base() {
    let data = temp_dir("deck-late-new-version");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    first(&data, &studio, &bytes);
    let dir = studio.decks().join("B");
    fs::rename(studio.decks().join(NAME), &dir).unwrap();
    status(&studio, "B", &Cancel::default()).unwrap();
    let v1 = canonical_ref("B", Kind::Version(1));
    let draft = revise(&data, &studio, &v1, WHO).unwrap();
    let late = dir.join("演示-v2.pptx");
    let foreign = change(&bytes, "迟到的新版", 1);
    let p = late.clone();
    let c = foreign.clone();
    let result = with_hook(move |at| {
        if at == "after_engine" { fs::write(&p, &c).unwrap(); }
        Ok(())
    }, || revise(&data, &studio, &draft.reference, WHO));
    assert!(matches!(result, Err(Rejected::Conflict(m)) if m.contains("迟到") && m.contains("v2")));
    assert!(matches!(publish(&data, &studio, &draft.reference), Err(Rejected::Conflict(m)) if m.contains("v2")));
    assert!(!late.exists());
    assert_eq!(fs::read(dir.join("B-v2.pptx")).unwrap(), foreign);
    assert_eq!(status(&studio, "B", &Cancel::default()).unwrap()["latest"]["version"], 2);
    draft::discard(&data, &studio, WHO, &draft.reference, &Cancel::default()).unwrap();
    assert!(matches!(revise(&data, &studio, &v1, WHO), Err(Rejected::Refused(m)) if m.contains("v2")));
}

#[test]
fn reuse_name_completes_pending_rename_before_new_logs() {
    let data = temp_dir("deck-reuse-unfollowed-name");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let old = create(&data, &studio, "A", &bytes, WHO).unwrap();
    fs::rename(studio.decks().join("A"), studio.decks().join("B")).unwrap();
    let new = create(&data, &studio, "A", &bytes, WHO).unwrap();
    status(&studio, "B", &Cancel::default()).unwrap();
    let logs = notes::log::entries(&studio).unwrap();
    assert_eq!(logs.iter().find(|e| e.id == old.entry).unwrap().path, canonical_ref("B", Kind::Draft(old.revision)));
    assert_eq!(logs.iter().find(|e| e.id == new.entry).unwrap().path, new.reference);
    assert_eq!(logs.iter().filter(|e| e.action == "rename").count(), 1);
}

/// 读回放不进这次对话的单份上限：不记读完（模型拿到的不会是被截短的那份）；放得下照常记
#[test]
fn readback_too_long_for_the_chat_is_not_marked_read() {
    let data = temp_dir("deck-readback-budget");
    let studio = setup(&data);
    let bytes = make("原稿", 3);
    let v = first(&data, &studio, &bytes);
    fs::write(studio.root.join(&v.reference), change(&bytes, "站主", 3)).unwrap();
    let tight = crate::harness::clear::within(40, || readback(&studio, None));
    assert!(matches!(&tight, Err(Rejected::Refused(m)) if m == readback::TOO_LONG), "{tight:?}");
    assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Edited(_))));
    let roomy = crate::harness::clear::within(4_000_000, || readback(&studio, None)).unwrap();
    assert!(roomy.data["next"].as_object().unwrap().is_empty());
    assert!(revise(&data, &studio, &v.reference, WHO).is_ok());
}
