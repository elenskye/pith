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

const WHO: Who<'_> = Who { client: "Claude", model: "test", merge: None };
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
    assert!(locate(&studio, &d.reference).unwrap().is_ok());
    readback(&studio, None).unwrap();
    let discard = draft::discard(&studio, WHO, &d.reference, &Cancel::default()).unwrap();
    assert!(notes::log_undo(&data, &studio, &discard).unwrap());
    assert!(locate(&studio, &d.reference).unwrap().is_ok());
    draft::discard(&studio, WHO, &d.reference, &Cancel::default()).unwrap();
    let d = revise(&data, &studio, &v1.reference, WHO).unwrap();
    let v2 = publish(&data, &studio, &d.reference).unwrap();
    assert_eq!(fs::read(&target).unwrap(), later);
    assert_eq!(fs::read(studio.decks().join(NAME).join(".pith/pristine/演示-v1.pptx")).unwrap(), original);
    assert!(notes::log_undo(&data, &studio, &v2.entry).unwrap());
    assert!(locate(&studio, &d.reference).unwrap().is_ok());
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
    let l = locate(&studio, "Decks/CAFE\u{301}/草稿-r2.pptx").unwrap().unwrap();
    assert_eq!(l.reference, b.reference);
    assert_eq!(l.kind, Kind::Draft(2));
    assert!(locate(&studio, l.path.to_str().unwrap()).unwrap().is_err());
    let v = publish(&data, &studio, &b.reference).unwrap();
    assert!(matches!(create(&data, &studio, "café", &bytes, WHO), Err(Rejected::Refused(_))));
    let path = studio.root.join(&v.reference);
    let alias = data.join("alias.pptx");
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    assert_eq!(locate(&studio, alias.to_str().unwrap()).unwrap().unwrap().reference, v.reference);
    assert_eq!(locate(&studio, path.to_str().unwrap()).unwrap().unwrap().kind, Kind::Version(1));
    let d = revise(&data, &studio, path.to_str().unwrap(), WHO).unwrap();
    assert!(matches!(revise(&data, &studio, &v.reference, WHO), Err(Rejected::Refused(_))));
    assert!(matches!(create(&data, &studio, &d.reference, &bytes, WHO), Err(Rejected::Refused(_))));
    fs::remove_file(path).unwrap();
    assert!(matches!(create(&data, &studio, "Café", &bytes, WHO), Err(Rejected::Refused(_))));
    assert!(locate(&studio, "ATT-1").is_none());
    assert!(locate(&studio, "Decks/Café/.pith/draft/r3.pptx").unwrap().is_err());
    assert!(locate(&studio, "Decks/Café/anything.pptx").unwrap().is_err());
}

#[test]
fn merging_and_ordered_undo() {
    let data = temp_dir("deck-merge");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let a = create(&data, &studio, NAME, &bytes, WHO).unwrap();
    let merge = Who { merge: Some(&a.entry), ..WHO };
    let b = revise(&data, &studio, &a.reference, merge).unwrap();
    let c = revise(&data, &studio, &b.reference, merge).unwrap();
    assert!(!c.new_entry);
    assert_eq!(notes::log::entries(&studio).unwrap().len(), 1);
    let d = revise(&data, &studio, &c.reference, WHO).unwrap();
    assert!(notes::log_undo(&data, &studio, &a.entry).is_err());
    assert!(notes::log_undo(&data, &studio, &d.entry).unwrap());
    assert!(locate(&studio, &c.reference).unwrap().is_ok());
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
    draft::discard(&studio, WHO, &d.reference, &Cancel::default()).unwrap();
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
    draft::discard(&studio, WHO, &b.reference, &Cancel::default()).unwrap();
    fs::remove_file(dir.join(".pith/pristine/演示-v1.pptx")).unwrap();
    revise(&data, &studio, &canonical_ref(NAME, Kind::Version(1)), WHO).unwrap();
    assert!(dir.join(".pith/pristine/演示-v1.pptx").is_file());
    let (_, a) = text::write(&data, &studio, WHO, NAME, "大纲.md", "旧", &Cancel::default()).unwrap();
    let (_, b) = text::write(&data, &studio, WHO, NAME, "大纲.md", "新", &Cancel::default()).unwrap();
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
        assert!(locate(&studio, &d.reference).unwrap().is_ok());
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
        out = readback::run(&studio, NAME, &readback::ReadbackArgs { after: Some(next.as_str().unwrap().into()), ..Default::default() }, &Cancel::default()).unwrap();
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
    draft::discard(&studio, WHO, &d.reference, &Cancel::default()).unwrap();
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
    assert!(locate(&studio, &d.reference).unwrap().is_ok());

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
        mathpix: Box::new(|| None), meter: None, images: data.join("images"), ledger: Some("off".into()),
    };
    let d = draft::write(&data, &studio, WHO, Target::Create { deck: NAME, template: "默认" }, &Cancel::default(), false, |_| {
        let mut out = caller.call("ppt_create", &json!({"name": "演示", "pages":[
            {"layout":"仅标题", "fill":[{"slot":"标题","text":"原稿0"}], "notes":"备注0"}
        ]}), false, &|| false, None)?;
        assert_eq!(out.outputs.len(), 1);
        Ok(out.outputs.remove(0).bytes)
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
        Ok(out.outputs.remove(0).bytes)
    }).unwrap();
    let v2 = publish(&data, &studio, &d.reference).unwrap();
    assert!(notes::log_undo(&data, &studio, &v2.entry).unwrap());
    assert!(locate(&studio, &d.reference).unwrap().is_ok());
}

#[test]
fn discard_retention_and_nonblocking_undo() {
    let data = temp_dir("deck-discard");
    let studio = setup(&data);
    let bytes = make("原稿", 1);
    let mut ids = Vec::new();
    for _ in 0..6 {
        let d = create(&data, &studio, NAME, &bytes, WHO).unwrap();
        ids.push(draft::discard(&studio, WHO, &d.reference, &Cancel::default()).unwrap());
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
    next.pending = Some(Pending { entry: entry.clone(), before: Box::new(before), publish: Some(1), stage: None, base_sha: None });
    atomic(&record::internal(&dir, "pristine", true).unwrap().join("演示-v1.pptx"), &bytes).unwrap();
    record::save(&dir, &next).unwrap();
    fs::write(dir.join("演示-v1.pptx"), change(&bytes, "站主", 1)).unwrap();
    for _ in 0..2 { status(&studio, NAME, &Cancel::default()).unwrap(); }
    assert_eq!(notes::log::entries(&studio).unwrap().iter().filter(|e| e.id == entry.id).count(), 1);
    assert!(locate(&studio, &d.reference).unwrap().is_err());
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
    assert!(locate(&studio, &d.reference).unwrap().is_ok());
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
    assert!(locate(&studio, &d.reference).unwrap().is_ok());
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
            assert!(locate(&studio, &d.reference).unwrap().is_ok());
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
    assert!(locate(&studio, &a.reference).unwrap().is_ok());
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
        let write = |s| text::write(&data, &studio, WHO, NAME, file, s, &Cancel::default()).unwrap().1.unwrap();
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
