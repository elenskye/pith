//! 整库导出 / 恢复与升级流程的测试（合成数据）。
//!
//! 升级流程（`docs/testing.md`）：
//! 1. 每个旧版本：把合成的完整库「投影」到那个版本（只留那时有的表和列）→ 升到最新 → App 的读取全部能用；
//! 2. 冻结的样本库 `src-tauri/fixtures/library-v*.json`（当时的代码生成的整库导出）→ 升到最新 → 同样的检查。
//!
//! 3.0.0 清库（0033，`db::RESET_VERSION`）：比它旧的库升上来只留设置、提示词、签名和旧角色设置，别的表都空（`assert_reset`）；
//! 清库后的表逐行核对；0037 另核对角色设置的迁移。3.0.0 以前的导出不再恢复。

use super::*;
use crate::db::tests::{TempDir, temp_dir};
use crate::edit::{self, CreatorInput, ItemPatch};
use crate::library::{self, ListQuery, Scope};
use crate::paths::DataPaths;

pub(crate) struct Lib {
    pub _dir: TempDir,
    pub paths: DataPaths,
    pub c: Connection,
}

fn new_lib(dir: &Path) -> (DataPaths, Connection) {
    let paths = DataPaths::new(dir.to_path_buf());
    paths.ensure().unwrap();
    let mut c = db::open(&paths.library_db).unwrap();
    db::migrate(&mut c, db::MIGRATIONS, &paths.backups).unwrap();
    crate::search::attach(&c, &paths.search_db).unwrap();
    (paths, c)
}

fn one<T: rusqlite::types::FromSql>(c: &Connection, sql: &str) -> T {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// 合成的「什么都有」的库：Zotero 合成夹具导入 + 手动新建的文献、App 里的标注、阅读位置、联网补全记录、「不是重复」、设置、没人用的标签。
pub(crate) fn rich_library(name: &str) -> Lib {
    let dir = temp_dir(name);
    let (paths, c) = new_lib(&dir.join("data"));
    let fx = zotero_import::fixture::build(&dir.join("fx")).unwrap();
    crate::import::zotero::run(&c, &paths, &fx.zotero_dir, &crate::import::zotero::Options { base_dir: Some(fx.base_dir.clone()) }).unwrap();

    let id = edit::item_create(&c, "book", None).unwrap();
    let mut p = ItemPatch { fields: [("title", "国富论（合成）"), ("date", "1776"), ("ISBN", "9780140449136")].map(|(k, v)| (k.to_string(), v.to_string())).into(), ..Default::default() };
    p.creators = Some(vec![CreatorInput { role: "author".into(), family: None, given: None, literal: Some("亚当·斯密".into()) }]);
    edit::item_update(&c, id, &p).unwrap();
    let pdf: i64 = one(&c, "SELECT id FROM attachments WHERE content_type = 'application/pdf' AND sha256 IS NOT NULL ORDER BY id LIMIT 1");
    let (a, b): (i64, i64) = c.query_row("SELECT MIN(id), MAX(id) FROM items", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    c.execute_batch(&format!(
        "INSERT INTO annotations (uid, attachment_id, kind, page_index, page_label, position, sort_key, text, comment, color, created_at, updated_at)
           VALUES ('01JAPPANNOTATION0000000000', {pdf}, 'highlight', 0, '1', '{{\"pageIndex\":0,\"rects\":[[72.5,700,300.25,712]]}}', '00000|000010|00080',
                   '合成的高亮', '评论 \"引号\"', '#ffd400', '2026-11-09T01:00:00.000Z', '2026-11-09T01:00:00.000Z');
         INSERT INTO reader_states (attachment_id, state, updated_at) VALUES ({pdf}, '{{\"pageIndex\":2,\"scale\":\"page-width\",\"top\":612.5}}', '2026-11-09T01:00:00.000Z');
         INSERT INTO metadata_lookups (item_id, identifier, trigger, status, source, record, changes, created_at, updated_at)
           VALUES ({id}, 'isbn:9780140449136', 'manual', 'found', 'openlibrary', '{{\"title\":\"The Wealth of Nations\"}}',
                   '[{{\"field\":\"title\",\"current\":\"国富论（合成）\",\"found\":\"The Wealth of Nations\",\"kind\":\"conflict\",\"state\":\"pending\"}}]',
                   '2026-11-09T01:00:00.000Z', '2026-11-09T01:00:00.000Z');
         INSERT INTO duplicate_dismissals (item_a, item_b, created_at) VALUES ({a}, {b}, '2026-11-09T01:00:00.000Z');
         INSERT INTO settings (key, value) VALUES ('metadata.enabled', '1'), ('metadata.email', 'someone@example.org'), ('chat_numbers:CONV-GONE', '{{}}');
         INSERT INTO tags (name) VALUES ('没人用的标签');"
    ))
    .unwrap();
    // 本机 PDF 已被挪走，读到哪仍在最近阅读记录里。
    let sha: String = one(&c, &format!("SELECT sha256 FROM attachments WHERE id = {pdf}"));
    crate::reader::local_save_state(&c, &sha, &serde_json::json!({"pageIndex": 1, "scale": "page-fit"})).unwrap();
    // v0.4：两份文本（英文连到这本书、中文对齐）、一次整章分析、一次反方（有来源）
    crate::concept::tests::sample(&c, &paths.backups, id);
    // 对话、提示词和知识库
    crate::chat::tests::sample(&c);
    // 1.3.0：种进知识库的本机文件（kb_files；块带引擎的编号和位置）
    let studio = crate::studio::resolve(&c, &paths.root);
    let rel = "Sources/Files/分工.md";
    let md = studio.abs(rel).unwrap();
    std::fs::create_dir_all(md.parent().unwrap()).unwrap();
    std::fs::write(&md, "# 分工\n\n第一段，讲熟练。\n\n## 市场\n\n第二段，讲市场的范围。\n").unwrap();
    crate::kb::files::plant(&c, &studio, &crate::kb::files::read(&md, None).unwrap().unwrap(), rel, None, "2026-11-30T10:00:00.000Z").unwrap().1.done(&studio);
    // 2.0.0 第 2 期：项目、挂的文件夹、第一段对话属于它
    crate::project::tests::sample(&c);
    // 2.0.0 第 10–17 期
    later_sample(&c, &paths, &dir, id);
    crate::search::rebuild(&c).unwrap();
    Lib { _dir: dir, paths, c }
}

/// 2.0.0 第 10–17 期的表：一段对话（读过一段、回答里引过，进证据账；站主那一句重答过、两版；压过一次），
/// 一条提示词，一个盯着的文件夹，一本书几个字段的来源，另有一个签名。
fn later_sample(c: &Connection, paths: &DataPaths, dir: &Path, item: i64) {
    use crate::chat::{run, store as chats};
    use crate::gateway::{Message, Part, Role as Who};
    use serde_json::json;
    const NOW: &str = "2026-12-05T10:00:00.000Z";
    const LATER: &str = "2026-12-05T11:00:00.000Z";
    let p: i64 = one(c, "SELECT MIN(id) FROM passages");
    let conv = chats::create(c, "分工和市场", NOW).unwrap();
    let asked = chats::add_message_id(c, &conv, "you", &json!({ "text": "分工和市场", "sent": "分工和市场" }), NOW).unwrap();
    let reply = |text: &str| {
        let turns = vec![
            Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: "k".into(), name: "kb_search".into(), input: json!({ "query": "分工" }), signature: None }] },
            Message { role: Who::User, parts: vec![Part::ToolResult { call_id: "k".into(), output: format!("[P{p}] 第一段，讲熟练。"), is_error: false, loaded: Vec::new(), images: vec![] }] },
            Message { role: Who::Assistant, parts: vec![Part::Text { text: format!("{text} [P{p}]") }] },
        ];
        json!({ "paragraphs": [format!("{text} [P{p}]")], "transcript": turns })
    };
    run::save_reply(c, &conv, "pith", None, &reply("熟练靠分工。"), NOW).unwrap();
    let position: i64 = one(c, &format!("SELECT position FROM messages WHERE id = {asked}"));
    let again = chats::add_variant(c, &conv, position, "分工和市场的关系", &json!({ "text": "分工和市场的关系", "sent": "分工和市场的关系" }), LATER).unwrap();
    run::save_reply(c, &conv, "pith", None, &reply("分工受市场范围限制。"), LATER).unwrap();
    chats::summary_add(c, &conv, again, &json!({ "text": "问过分工和市场。", "block": "（前情）问过分工和市场。", "handles": [format!("P{p}")] }), 1200, 300, 0.002, "claude-haiku-5-5", LATER).unwrap();
    crate::prompts::save(c, "精读", "逐段读，标出论证和例子。", NOW).unwrap();
    let watched = dir.join("watched");
    std::fs::create_dir_all(&watched).unwrap();
    crate::import::watch::add(c, &watched.to_string_lossy(), &dir.join("home"), &paths.root, NOW).unwrap();
    for (field, by) in [("title", edit::By::user()), ("date", edit::By::of(edit::By::LOOKUP, Some("openlibrary"))), (edit::CREATORS, edit::By::of(edit::By::IMPORT, None))] {
        edit::set_source(c, item, field, &by, true, NOW).unwrap();
    }
    c.execute("INSERT INTO signatures (kind, data, created_at) VALUES ('text', ?1, ?2)", rusqlite::params![json!({ "text": "亚当", "fontFamily": "serif" }).to_string(), NOW]).unwrap();
    // 3.4.0：OpenAlex 记录与一条联网搜索快照（原件落在 Sources/Web/search/ 并进原文层）
    c.execute(
        "INSERT INTO item_openalex (item_id, doi, openalex_id, refs, fetched_at) VALUES (?1, '10.5555/sample.rich', 'W9000001', '[\"W9000002\"]', ?2)",
        rusqlite::params![item, NOW],
    )
    .unwrap();
    let studio = crate::studio::resolve(c, &paths.root);
    let search_md = "# 搜索：分工与市场\n\n来源：DeepSeek · 搜于 2026-12-05 · 共 1 条\n\n## 第 1 条\n### 分工与市场\n- 网址：https://news.example.com/division\n\n分工受市场范围限制。\n";
    let search_sha = zotero_import::util::sha256_hex(search_md.as_bytes());
    crate::web::snapshot::put_text(&paths.root, &search_sha, search_md).unwrap();
    let search_rel = crate::sources::write_new(&studio, "Sources/Web/search", "搜索：分工与市场", "md", search_md.as_bytes()).unwrap();
    let search_page = crate::web::store::save(
        c,
        &crate::web::store::NewPage {
            url: "search://deepseek/web?q=分工与市场",
            final_url: "search://deepseek/web?q=分工与市场",
            title: "搜索：分工与市场",
            sha256: &search_sha,
            ext: "md",
            kind: "search",
            fetched_at: NOW,
            path: Some(&search_rel),
            size: Some(search_md.len() as i64),
            blocks: vec![crate::web::store::NewBlock {
                role: "body".into(),
                heading: "https://news.example.com/division".into(),
                text: "分工与市场\n网址：https://news.example.com/division\n分工受市场范围限制。".into(),
                page: None,
                key: Some("s-1-division".into()),
                label: "第 1 条".into(),
            }],
            ..Default::default()
        },
        Some(&conv),
    )
    .unwrap();
    crate::kb::store::plant_web(c, search_page, NOW).unwrap();
}

fn digests(t: &BTreeMap<String, Table>) -> BTreeMap<String, Digest> {
    t.iter().map(|(k, v)| (k.clone(), v.digest())).collect()
}

fn export_of(lib: &Lib, to: &Path) -> ExportReport {
    std::fs::create_dir_all(to).unwrap();
    export(&snapshot(&lib.c).unwrap(), &lib.paths.studio(), to, "0.1.0-test").unwrap()
}

/// App 的读取在这个库上全部能用（升级、恢复之后跑）
fn exercise(c: &Connection) {
    assert_eq!(one::<String>(c, "PRAGMA integrity_check"), "ok");
    assert_eq!(one::<i64>(c, "SELECT COUNT(*) FROM pragma_foreign_key_check"), 0, "外键都对得上");
    library::overview(c).unwrap();
    for scope in [Scope::All, Scope::Unfiled, Scope::Trash, Scope::Missing, Scope::Duplicates, Scope::Review] {
        library::items_list(c, &ListQuery::of(scope)).unwrap();
    }
    let ids = |sql: &str| -> Vec<i64> { c.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect() };
    for id in ids("SELECT id FROM items") {
        library::item_get(c, id).unwrap();
        crate::metadata::latest(c, id).unwrap();
    }
    for id in ids("SELECT id FROM attachments") {
        library::attachment_get(c, id).unwrap();
    }
    for id in ids("SELECT DISTINCT attachment_id FROM annotations") {
        crate::reader::annotations_list(c, id).unwrap();
        crate::reader::reader_get(c, id).unwrap();
    }
    for id in ids("SELECT id FROM notes") {
        library::note_get(c, id).unwrap();
    }
    for id in ids("SELECT id FROM collections") {
        library::collection_get(c, id).unwrap();
    }
    library::collections_list(c).unwrap();
    library::tags_list(c).unwrap();
    for r in crate::import::runs_list(c).unwrap() {
        crate::import::runs_get(c, r.id).unwrap();
    }
    crate::metadata::settings_get(c).unwrap();
    for t in crate::concept::store::texts_list(c).unwrap() {
        let text = crate::concept::store::text_load(c, &t.uid).unwrap();
        // 原著和译本的对齐：旧版本存的（0008，算法 1）读到时按现在的算法重算、存回去，每一章都有结果
        if let Some((other, true)) = crate::concept::store::partner(c, &t.uid).unwrap() {
            let translation = crate::concept::store::text_load(c, &other).unwrap();
            let al = crate::concept::store::alignment_ensure(c, &t.uid, &text, &other, &translation, "2026-11-15T10:00:00.000Z").unwrap();
            assert_eq!(al, concept_engine::align::align(&text, &translation));
            assert!(!al.units.is_empty() && al.mismatched().is_empty());
            assert_eq!(crate::concept::store::alignment_meta(c, &t.uid, &other).unwrap().map(|m| m.0), Some(concept_engine::align::VERSION));
            assert_eq!(crate::concept::store::alignment_load(c, &t.uid, &other).unwrap(), Some(al));
        }
    }
    crate::chat::store::chat_prompt(c).unwrap();
    for s in crate::chat::store::list(c).unwrap() {
        crate::chat::store::get(c, &s.uid).unwrap();
        crate::project::store::of_conversation(c, &s.uid).unwrap();
    }
    for p in crate::project::store::list(c).unwrap() {
        crate::project::store::get(c, &p.uid).unwrap();
    }
    for m in crate::kb::store::materials(c).unwrap() {
        crate::kb::store::material_get(c, &m.uid).unwrap();
        crate::kb::read::view(c, m.id, None, None).unwrap();
    }
    crate::search::rebuild(c).unwrap();
}

// ---------------- 导出 ----------------

/// 合成库里每张表都有数据（升级测试、导出恢复才有东西可比；新表空着就是空对空）
#[test]
fn the_sample_fills_the_newer_tables() {
    let lib = rich_library("tr-sample-rows");
    for t in ["chat_evidence", "chat_summaries", "prompts", "signatures", "library_watch", "field_sources", "projects", "kb_files", "concept_texts", "item_openalex", "local_reader_states"] {
        assert!(one::<i64>(&lib.c, &format!("SELECT COUNT(*) FROM {t}")) > 0, "{t} 是空的");
    }
    assert!(one::<i64>(&lib.c, "SELECT COUNT(*) FROM web_pages WHERE kind = 'search'") > 0, "搜索快照是空的");
    assert!(!table_names(&lib.c).unwrap().iter().any(|t| t == "roles"));
    assert!(one::<i64>(&lib.c, "SELECT COUNT(*) FROM messages WHERE variant > 1 AND parent_id IS NOT NULL") > 0, "重答过的两版");
    assert!(one::<i64>(&lib.c, "SELECT COUNT(*) FROM conversations WHERE leaf_id IS NOT NULL") > 0);
    assert!(one::<i64>(&lib.c, "SELECT COUNT(*) FROM chat_evidence WHERE cited = 1") > 0, "回答里引过");
}

#[test]
fn export_writes_folder_and_passes_self_check() {
    let lib = rich_library("tr-export");
    let out = lib._dir.join("out");
    let r = export_of(&lib, &out);
    let dir = PathBuf::from(&r.path);
    assert!(dir.file_name().unwrap().to_string_lossy().starts_with("Pith 导出 "));
    assert!(dir.join(JSON_NAME).is_file() && dir.join("README.txt").is_file());
    let names: Vec<String> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 1, "没有留下半成品：{names:?}");

    // 自检：每张表都核对过，全部一致
    let tables = table_names(&lib.c).unwrap();
    assert_eq!(r.checks.len(), tables.len());
    assert!(r.checks.iter().all(|c| c.ok), "{:?}", r.checks);
    assert_eq!(r.checks[0].label, "文献");
    let items: usize = one::<i64>(&lib.c, "SELECT COUNT(*) FROM items") as usize;
    assert_eq!((r.counts.items, r.checks[0].source, r.checks[0].stored), (items, items, items));
    assert!(r.missing_files.is_empty());

    // 原件：照相对 Studio 的路径放，与 files.json、库里记着的一一对应，内容一致
    let files = studio_files(&lib.c).unwrap();
    assert!(files.iter().any(|f| f.path.ends_with("images/fig1.png")), "快照旁边的资源文件也在");
    let listed: Vec<StudioFile> = serde_json::from_slice(&std::fs::read(dir.join(FILES_JSON)).unwrap()).unwrap();
    assert_eq!(listed, files);
    assert!(files.iter().any(|f| f.path.starts_with("Sources/Files/")), "种进知识库的本机文件抄在 Sources/Files/，跟着导出");
    for f in &files {
        assert!(f.path.starts_with("Library/") || f.path.starts_with("Sources/"), "{}", f.path);
        let p = dir.join(FILES_DIR).join(&f.path);
        assert_eq!(std::fs::metadata(&p).unwrap().len(), f.size);
        assert_eq!(zotero_import::util::hash_file(&p).unwrap().0, f.sha256);
        assert!(!std::fs::metadata(&p).unwrap().permissions().readonly(), "导出里的文件可以随意删");
    }

    // library.json：一行一条记录，能被普通 JSON 工具读
    let text = std::fs::read_to_string(dir.join(JSON_NAME)).unwrap();
    let v: J = serde_json::from_str(&text).unwrap();
    assert_eq!(v["format"], FORMAT);
    assert_eq!(v["formatVersion"], FORMAT_VERSION);
    assert_eq!(v["schemaVersion"], db::latest());
    assert_eq!(v["tables"]["items"].as_array().unwrap().len(), items);
    assert!(text.contains("\"title\":\"国富论（合成）\""), "中文不转义");
    assert!(text.lines().any(|l| l.starts_with("{\"id\":") && l.contains("\"uid\":")));
    let readme = std::fs::read_to_string(dir.join("README.txt")).unwrap();
    assert!(readme.contains(&format!("文献 {items} 条")), "{readme}");

    // 同一秒再导出一次：不覆盖
    let again = export_of(&lib, &out);
    assert_ne!(again.path, r.path);
}

fn take_out(p: &Path) {
    let mut perm = std::fs::metadata(p).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    std::fs::set_permissions(p, perm).unwrap();
    std::fs::remove_file(p).unwrap();
}

#[test]
fn export_reports_files_missing_from_the_studio_and_finds_moved_ones() {
    let lib = rich_library("tr-export-missing");
    let studio = lib.paths.studio();
    let files = studio_files(&lib.c).unwrap();
    take_out(&studio.abs(&files[0].path).unwrap());
    // 站主在 Finder 里挪过、还没认回来的：按内容找到，照记着的路径导出
    let moved = studio.abs(&files[1].path).unwrap();
    let elsewhere = studio.library().join("挪过").join(moved.file_name().unwrap());
    std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    std::fs::rename(&moved, &elsewhere).unwrap();
    let r = export_of(&lib, &lib._dir.join("out"));
    assert_eq!(r.missing_files, vec![files[0].path.clone()]);
    assert!(Path::new(&r.path).join(FILES_DIR).join(&files[1].path).is_file());
    assert!(r.checks.iter().all(|c| c.ok), "数据照常导出");
}

/// 导出期间换了 Studio 位置：这次导出删掉、报错，不留半成品
#[test]
fn export_is_dropped_when_the_studio_moves_meanwhile() {
    let lib = rich_library("tr-export-moved");
    let out = lib._dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let snap = snapshot(&lib.c).unwrap();
    let asked = std::cell::Cell::new(0);
    let err = export_while(&snap, &lib.paths.studio(), &out, "0.1.0-test", || {
        asked.set(asked.get() + 1);
        false
    })
    .unwrap_err();
    assert!(err.contains("换了 Studio 位置"), "{err}");
    assert_eq!(asked.get(), 1);
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    assert!(export_while(&snap, &lib.paths.studio(), &out, "0.1.0-test", || true).is_ok());
}

// ---------------- 从导出恢复 ----------------

#[test]
fn released_exports_restore_the_chat_prompt_and_default_preset() {
    use crate::chat::store;
    use crate::gateway::presets::{self, Slot};

    for (version, schema_version) in [("3.0.0", 35), ("3.1.0", 36)] {
        let dir = temp_dir("restore-role-settings");
        let mut old = Connection::open_in_memory().unwrap();
        db::upgrade(&mut old, &db::MIGRATIONS[..schema_version], None).unwrap();
        let prompt = "每个判断都给出处。";
        old.execute(
            "INSERT INTO roles (uid, name, mark, prompt, model, created_at, updated_at) VALUES ('pith', '旧角色', '研', ?1, 'ember', 't', 't')",
            [prompt],
        ).unwrap();
        crate::metadata::put_setting(&old, presets::SLOTS_KEY, Some(r#"{"import":"neon","format":"fable"}"#)).unwrap();
        let (_, mut live) = new_lib(&dir.join("data"));
        let studio = Studio::new(dir.join("Studio"));
        let out = dir.join("out");
        std::fs::create_dir(&out).unwrap();
        let exported = export(&snapshot(&old).unwrap(), &studio, &out, version).unwrap();
        let prepared = prepare_export(Path::new(&exported.path), Some(&studio), false).unwrap();
        assert!(prepared.rebuilt.contains_key("roles"));
        let report = apply(&mut live, &studio, prepared, None).unwrap();

        assert_eq!((report.from_schema, report.to_schema), (schema_version as i64, db::latest()));
        assert!(report.checks.iter().all(|c| c.ok));
        assert!(columns(&live, "roles").unwrap().is_empty());
        assert_eq!(store::chat_prompt(&live).unwrap(), prompt);
        let slots = presets::load_in(&live).unwrap().slots;
        assert_eq!((slots[&Slot::Chat].as_str(), slots[&Slot::Import].as_str()), ("ember", "neon"));
        assert_eq!(slots.len(), Slot::ALL.len() - 2, "「导图」「阅读」空着");
    }
}

#[test]
fn export_then_restore_reproduces_every_table() {
    use crate::gateway::presets::{self, Slot};

    use crate::chat::store;
    use serde_json::json;

    let lib = rich_library("tr-roundtrip");
    let now = "2026-12-05T10:00:00.000Z";
    let uid = store::create(&lib.c, "旧回答", now).unwrap();
    store::add_message_id(&lib.c, &uid, "you", &json!({"text":"问"}), now).unwrap();
    let turns: Vec<_> = ["kimi", "stepfun", "openrouter"].into_iter().map(|provider| json!({
        "role":"assistant", "parts":[
            {"type":"reasoning","text":"想","opaque":{"origin":{"provider":provider,"model":"old"},"data":{}}},
            {"type":"text","text":"旧正文"}
        ]
    })).collect();
    let body = json!({"paragraphs":["旧正文"],"transcript":turns});
    store::add_message_id(&lib.c, &uid, "pith", &body, now).unwrap();
    lib.c.execute("UPDATE conversations SET preset = 'step' WHERE uid = ?1", [&uid]).unwrap();
    for (slot, preset) in [(Slot::Worker, "fable"), (Slot::Member, "ember"), (Slot::Auditor, "qwen")] {
        presets::set_slot(&lib.c, slot, preset).unwrap();
    }
    lib.c.execute_batch(
        "INSERT INTO tool_access VALUES ('claude', 'pith_save_note', 0);
         INSERT INTO tool_calls VALUES ('claude', 'pith_save_note', 2, '2026-12-13T00:00:00.000Z');
         INSERT INTO tool_clients VALUES ('claude', 'Claude-AI', '2026-12-13T00:00:00.000Z', '2026-12-13T00:00:00.000Z');",
    ).unwrap();
    let r = export_of(&lib, &lib._dir.join("out"));
    let before = dump(&lib.c).unwrap();

    // 恢复到另一个全新的库（换电脑 / 开发版 → 正式版）
    let other = temp_dir("tr-roundtrip-target");
    let (paths, mut live) = new_lib(&other.join("data"));
    edit::item_create(&live, "book", None).unwrap();
    let studio = Studio::new(other.join("Studio elsewhere"));
    let preview = inspect(Path::new(&r.path), &studio).unwrap();
    assert_eq!((preview.schema_version, preview.app_version.as_str(), preview.missing_files), (db::latest(), "0.1.0-test", 0));
    assert_eq!(preview.counts, r.counts);

    let _ = &paths;
    let p = prepare_export(Path::new(&r.path), Some(&studio), false).unwrap();
    let report = apply(&mut live, &studio, p, Some("x".into())).unwrap();
    assert!(report.checks.iter().all(|c| c.ok) && report.checks.len() == before.len());
    assert_eq!((report.from_schema, report.to_schema, report.missing_files), (db::latest(), db::latest(), 0));
    let files = studio_files(&lib.c).unwrap();
    assert_eq!((report.files_copied, report.files_kept), (files.len(), 0));
    assert_eq!(report.counts, r.counts);

    // 每张表逐行一模一样（含编号、时间、来源的原始数据）
    let after = dump(&live).unwrap();
    assert_eq!(after.keys().collect::<Vec<_>>(), before.keys().collect::<Vec<_>>());
    for (t, rows) in &before {
        assert_eq!(&after[t].rows, &rows.rows, "{t}");
    }
    let old = store::get(&live, &uid).unwrap();
    assert_eq!(old.preset_effective, "ember");
    assert_eq!(old.messages[1].body, body);
    let restored: Vec<crate::gateway::Message> = serde_json::from_value(old.messages[1].body["transcript"].clone()).unwrap();
    assert_eq!(restored.iter().map(|m| m.text()).collect::<Vec<_>>(), ["旧正文"; 3]);
    let slots = presets::load_in(&live).unwrap().slots;
    assert_eq!(
        (slots[&Slot::Worker].as_str(), slots[&Slot::Member].as_str(), slots[&Slot::Auditor].as_str()),
        ("fable", "ember", "qwen")
    );
    exercise(&live);
    // 原件：放回 Studio 的同一个相对位置，只读，内容一样
    for f in &files {
        let p = studio.abs(&f.path).unwrap();
        assert!(std::fs::metadata(&p).unwrap().permissions().readonly());
        assert_eq!(zotero_import::util::hash_file(&p).unwrap().0, f.sha256);
    }

    // 再恢复一次同一份：一样的跳过；那里换成了内容不同的：不覆盖、记一笔
    let changed = studio.abs(&files[0].path).unwrap();
    take_out(&changed);
    std::fs::write(&changed, "站主自己放的").unwrap();
    let p = prepare_export(Path::new(&r.path), Some(&studio), false).unwrap();
    let again = apply(&mut live, &studio, p, None).unwrap();
    assert_eq!((again.files_copied, again.files_kept), (0, 1));
    assert_eq!(std::fs::read_to_string(&changed).unwrap(), "站主自己放的");
}

#[test]
fn edited_or_foreign_exports_are_refused() {
    let lib = rich_library("tr-refuse");
    let r = export_of(&lib, &lib._dir.join("out"));
    let dir = PathBuf::from(&r.path);
    let json = dir.join(JSON_NAME);
    let original = std::fs::read_to_string(&json).unwrap();
    let store = &lib.paths.studio();
    let refuse = |text: &str| -> String {
        std::fs::write(&json, text).unwrap();
        let e = inspect(&dir, store).unwrap_err();
        assert!(prepare_export(&dir, Some(store), false).is_err());
        e
    };

    let e = refuse(&original.replacen("国富论（合成）", "国富论（被改过）", 1));
    assert!(e.contains("文献") && e.contains("校验值对不上"), "{e}");
    let e = refuse(&original.replacen(&format!("\"formatVersion\": {FORMAT_VERSION},"), &format!("\"formatVersion\": {},", FORMAT_VERSION + 1), 1));
    assert!(e.contains("比这个 App 新"), "{e}");
    // 3.0.0 以前的导出（格式版本 1）：旧版本，不恢复
    let e = refuse(&original.replacen(&format!("\"formatVersion\": {FORMAT_VERSION},"), "\"formatVersion\": 1,", 1));
    assert!(e.contains("旧版本"), "{e}");
    let e = refuse(&original.replacen(&format!("\"schemaVersion\": {},", db::latest()), &format!("\"schemaVersion\": {},", db::latest() + 1), 1));
    assert!(e.contains("比这个 App 新"), "{e}");
    let e = refuse(&original.replacen("\"research-lab-library\"", "\"pomelo-export\"", 1));
    assert!(e.contains("不是 Pith"), "{e}");
    // 从中间截断（退到字符边界：导出里有中文，按字节对半切可能落在一个字中间）
    let half = (0..=original.len() / 2).rev().find(|&i| original.is_char_boundary(i)).unwrap();
    let e = refuse(&original[..half]);
    assert!(e.contains("不完整或已损坏"), "{e}");
    // 去掉一张表（连同它的校验值）：缺表
    let mut v: J = serde_json::from_str(&original).unwrap();
    v["tables"].as_object_mut().unwrap().remove("reader_states");
    v["digests"].as_object_mut().unwrap().remove("reader_states");
    std::fs::write(&json, v.to_string()).unwrap();
    let e = prepare_export(&dir, Some(store), false).err().unwrap();
    assert!(e.contains("缺少「阅读位置」"), "{e}");

    std::fs::remove_file(&json).unwrap();
    assert!(inspect(&dir, store).unwrap_err().contains("不是 Pith 的整库导出"));
}

#[test]
fn missing_or_damaged_files_are_reported_not_fatal() {
    let lib = rich_library("tr-files");
    let r = export_of(&lib, &lib._dir.join("out"));
    let dir = PathBuf::from(&r.path);
    let files = studio_files(&lib.c).unwrap();
    // 删掉一个、改坏一个（大小不变）
    std::fs::remove_file(dir.join(FILES_DIR).join(&files[0].path)).unwrap();
    let p1 = dir.join(FILES_DIR).join(&files[1].path);
    let mut bytes = std::fs::read(&p1).unwrap();
    bytes[0] ^= 0xff;
    std::fs::write(&p1, bytes).unwrap();

    let other = temp_dir("tr-files-target");
    let (paths, mut live) = new_lib(&other.join("data"));
    let studio = paths.studio();
    assert_eq!(inspect(&dir, &studio).unwrap().missing_files, 1, "预览只看大小");
    let p = prepare_export(&dir, Some(&studio), false).unwrap();
    let report = apply(&mut live, &studio, p, None).unwrap();
    assert_eq!((report.files_copied, report.missing_files), (files.len() - 2, 2), "坏文件不放回去");
    assert!(!studio.abs(&files[1].path).unwrap().exists());
    assert_eq!(std::fs::read_dir(studio.library()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".incoming")).count(), 0, "没留临时文件");
    // Studio 里本来就有的（恢复到原来的库）：导出里缺也不算缺
    assert_eq!(inspect(&dir, &lib.paths.studio()).unwrap().missing_files, 0);
    // 清单里的路径想写到 Studio 外面：整份不认
    std::fs::write(dir.join(FILES_JSON), format!(r#"[{{"path":"../evil.pdf","sha256":"{}","size":1}}]"#, files[2].sha256)).unwrap();
    assert!(inspect(&dir, &studio).is_err());
}

// ---------------- 升级 ----------------

fn maps(t: &BTreeMap<String, Table>) -> BTreeMap<String, Vec<serde_json::Map<String, J>>> {
    let mut rows: BTreeMap<String, Vec<serde_json::Map<String, J>>> =
        t.iter().map(|(k, v)| (k.clone(), v.rows.iter().map(|r| serde_json::from_str(r).unwrap()).collect())).collect();
    // 0037、0038 删了几个非空列，投影回旧版时补上那时的默认值。
    for row in rows.get_mut("conversations").unwrap() {
        row.insert("role_uid".into(), J::from("pith"));
        row.insert("kbs".into(), J::from("[]"));
    }
    for row in rows.get_mut("projects").unwrap() {
        row.insert("suggest_handoff".into(), J::from(1));
        row.insert("kbs".into(), J::from("[]"));
    }
    // 0038 删的列同样补回当时的默认值。
    for row in rows.get_mut("kb_materials").unwrap() {
        row.insert("stage".into(), J::from(0));
    }
    // 对话设置由旧版的 roles 行提供。
    rows.get_mut("settings").unwrap().retain(|r| r["key"] != "chat.prompt" && r["key"] != "model.slots");
    rows
}

/// 把完整的库投影到第 `v` 版：只留那时有的表和列（migration 只加不改，所以这就是当时的库会有的样子）
fn project(full: &BTreeMap<String, Table>, v: usize) -> (Connection, BTreeMap<String, Table>) {
    let mut c = Connection::open_in_memory().unwrap();
    db::configure(&c).unwrap();
    db::upgrade(&mut c, &db::MIGRATIONS[..v], None).unwrap();
    let written = load(&mut c, &maps(full), false).unwrap();
    (c, written)
}

#[test]
fn migrations_only_add() {
    // 投影的前提：migration 只建表、加列、建索引，不改、不删已有的数据。
    // 例外（各有自己的升级测试）：0022 重建 passages（编号不重用），见 `passage_ids_survive_the_rebuild`；
    // 0032 删旧事实调查的表和 `reports.legacy_run`，见 `old_research_tables_are_dropped`；
    // 0033 是 3.0.0 清库，见 `old_libraries_are_reset_keeping_settings` 和 `assert_reset`；
    // 0037 搬角色设置并删表和列，见 `v36_role_settings_upgrade`；
    // 0038 知识库并成原文层、删旧材料和表、列，见 `v37_source_layer_upgrade`；
    // 0042 重建 tags、creators（编号不重用），见 `tag_and_creator_ids_survive_the_rebuild`。
    for m in db::MIGRATIONS.iter().filter(|m| ![22, 32, db::RESET_VERSION, 37, 38, 42].contains(&m.version)) {
        let sql = m.sql.to_uppercase();
        for bad in ["UPDATE ", "DELETE ", "DROP ", "INSERT ", "RENAME "] {
            let hit = sql.lines().filter(|l| !l.trim_start().starts_with("--")).any(|l| l.contains(bad) && !l.contains("ON DELETE") && !l.contains("ON UPDATE"));
            assert!(!hit, "{:04}_{} 含有 {bad}：投影式的升级测试不再成立，需要为它单独写升级测试", m.version, m.name);
        }
    }
}

/// 现在的代码读 `kb_files.copy_path`（0035）：在旧版的库上调它之前补上这一列（App 里的库总在最新版）
fn with_copy_path(c: &Connection) {
    let has: bool = one::<i64>(c, "SELECT COUNT(*) FROM pragma_table_info('kb_files') WHERE name = 'copy_path'") > 0;
    if !has {
        c.execute_batch("ALTER TABLE kb_files ADD COLUMN copy_path TEXT").unwrap();
    }
}

/// 0022 重建 passages（AUTOINCREMENT）：编号、图挂的块原样留着，旧的 [P123] 还打得开；删了编号最大的再加，不会重用
#[test]
fn passage_ids_survive_the_rebuild() {
    let lib = rich_library("tr-passage-ids");
    let (mut c, _) = project(&dump(&lib.c).unwrap(), 21);
    let max: i64 = one(&c, "SELECT MAX(id) FROM passages");
    let (material, top): (i64, i64) = c.query_row("SELECT material_id, id FROM passages ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    c.execute("INSERT INTO kb_images (material_id, passage_id, seq, src) VALUES (?1, ?2, 900, 'a.png')", rusqlite::params![material, top]).unwrap();
    let rows = |c: &Connection| -> Vec<(i64, i64, i64, String)> {
        c.prepare("SELECT id, material_id, seq, text FROM passages ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().map(Result::unwrap).collect()
    };
    let before = rows(&c);
    assert!(before.len() > 3);
    with_copy_path(&c);
    let cite_before = crate::kb::cite::cites(&c, &[crate::kb::cite::Handle::P(top)]).unwrap();
    assert_eq!(cite_before.len(), 1);

    // 升到清库之前那一版（再往上块都清空了）
    db::upgrade(&mut c, &db::MIGRATIONS[..db::RESET_VERSION as usize - 1], None).unwrap();
    assert_eq!(rows(&c), before, "编号和内容原样");
    assert_eq!(one::<i64>(&c, "SELECT passage_id FROM kb_images WHERE seq = 900"), top, "图还挂在原来的块上");
    let sql: String = one(&c, "SELECT sql FROM sqlite_master WHERE name = 'passages'");
    assert!(sql.contains("AUTOINCREMENT") && sql.contains("STRICT"), "{sql}");
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM sqlite_master WHERE name = 'passages_anchor'"), 1);
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%keep%' OR name = 'passages_v22'"), 0);
    with_copy_path(&c);
    let cite_after = crate::kb::cite::cites(&c, &[crate::kb::cite::Handle::P(top)]).unwrap();
    assert_eq!(cite_after, cite_before, "旧的引用打开还是同一段");
    let at = crate::kb::commands::passage_where(&c, crate::kb::cite::Handle::P(top)).unwrap().unwrap();
    assert_eq!(at.material, one::<String>(&c, &format!("SELECT uid FROM kb_materials WHERE id = {material}")), "知识库面板里点 [P{top}] 还是那份材料");
    crate::search::attach_memory(&c).unwrap();
    exercise(&c);

    // 删了编号最大的那份材料，再写一块：新编号比以前所有的都大
    c.execute("DELETE FROM kb_materials WHERE id = ?1", [material]).unwrap();
    let other: i64 = one(&c, "SELECT id FROM kb_materials ORDER BY id LIMIT 1");
    c.execute("INSERT INTO passages (material_id, seq, text) VALUES (?1, 9999, '新的一段。')", [other]).unwrap();
    let newest: i64 = one(&c, "SELECT MAX(id) FROM passages");
    assert!(newest > max, "删了 P{max} 再加，新的是 P{newest}，不重用");
}

/// 0032：冻结的第 31 版样本库（有两次旧调查、一份报告）升到第 32 版：九张旧表、`reports.legacy_run` 和它的索引、迁过的标记都没了，
/// 别的表（报告去掉那一列）逐行一样（再往上的清库见 `old_libraries_are_reset_keeping_settings`）
#[test]
fn old_research_tables_are_dropped() {
    let env = frozen(&fixtures_dir().join("library-v31.json"));
    let mut c = Connection::open_in_memory().unwrap();
    db::configure(&c).unwrap();
    db::upgrade(&mut c, &db::MIGRATIONS[..31], None).unwrap();
    let written = load(&mut c, &env.tables, true).unwrap();
    assert!(one::<i64>(&c, "SELECT COUNT(*) FROM research_runs") > 0 && one::<i64>(&c, "SELECT COUNT(*) FROM research_facts") > 0, "样本库里有旧调查");
    c.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('reports.v1', '1')", []).unwrap();
    let kept = |t: &str| !t.starts_with("research_") && t != "settings";
    let cols = |t: &str, all: &[String]| -> Vec<String> { all.iter().filter(|c| !(t == "reports" && *c == "legacy_run")).cloned().collect() };
    let before: BTreeMap<String, Digest> = written.iter().filter(|(t, _)| kept(t)).map(|(t, rows)| (t.clone(), dump_table(&c, t, &cols(t, &rows.columns)).unwrap().digest())).collect();
    assert!(before.contains_key("reports"));

    assert_eq!(db::upgrade(&mut c, &db::MIGRATIONS[..32], None).unwrap(), 32);
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'research_%'"), 0, "表和索引都删了");
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM pragma_table_info('reports') WHERE name = 'legacy_run'"), 0);
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM sqlite_master WHERE name = 'reports_legacy_run'"), 0);
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM settings WHERE key = 'reports.v1'"), 0);
    for (t, d) in &before {
        assert_eq!(&dump_table(&c, t, &cols(t, &written[t].columns)).unwrap().digest(), d, "「{}」升级后变了", label(t));
    }
}

/// 冻结的样本库里的表（不看格式版本：3.0.0 以前的是格式版本 1，`read_envelope` 不收）
fn frozen(path: &Path) -> Envelope {
    parse_envelope(serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()).unwrap()
}

/// 清库时整张留着的表
const KEPT: [&str; 3] = ["settings", "prompts", "signatures"];
/// 0033 删掉的表
const DROPPED: [&str; 13] =
    ["concept_runs", "concept_steps", "concept_cards", "concept_sentences", "concept_anchors", "concept_relations", "concept_sources", "concept_rejected", "concept_aligned", "reports", "report_versions", "chat_tasks", "project_tasks"];

/// 升级前记下的：留着的表（这一版有的、这一版的列）和旧角色设置
struct Before {
    kept: BTreeMap<String, (Vec<String>, Digest)>,
    rows: BTreeMap<String, Table>,
    role_settings: Option<(String, String)>,
}

fn role_settings(c: &Connection) -> Option<(String, String)> {
    if columns(c, "roles").unwrap().is_empty() {
        return None;
    }
    use rusqlite::OptionalExtension as _;
    c.query_row("SELECT prompt, model FROM roles WHERE uid = 'pith'", [], |r| Ok((r.get(0)?, r.get(1)?))).optional().unwrap()
}

fn before_reset(c: &Connection) -> Before {
    let (mut kept, mut rows) = (BTreeMap::new(), BTreeMap::new());
    for t in KEPT {
        let cols = columns(c, t).unwrap();
        if !cols.is_empty() {
            let mut table = dump_table(c, t, &cols).unwrap();
            // 按对话记的编号账跟着对话清掉，不算留着的设置
            table.rows.retain(|r| !r.contains("\"chat_numbers:"));
            kept.insert(t.to_string(), (cols, table.digest()));
            rows.insert(t.to_string(), table);
        }
    }
    Before { kept, rows, role_settings: role_settings(c) }
}

/// 表结构（主库）：建表、索引的 SQL
fn schema(c: &Connection) -> Vec<(String, String, Option<String>)> {
    c.prepare("SELECT type, name, sql FROM main.sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
}

/// 清库以后：留着的逐行一样，默认角色的设置已迁移，别的表都空，删掉的表不在，表结构和新库一样。
/// `started`：App 已经照常启动过（启动时会补几条设置，比如默认的模型）：旧的那些行都还在、一字不差就行
fn assert_reset(c: &Connection, b: &Before, what: &str, started: bool) {
    for (t, (cols, d)) in &b.kept {
        let mut now = dump_table(c, t, cols).unwrap();
        if t == "settings" && b.role_settings.is_some() {
            now.rows.retain(|r| !r.starts_with("{\"key\":\"chat.prompt\"") && !r.starts_with("{\"key\":\"model.slots\""));
        }
        if started {
            let missing: Vec<&String> = b.rows[t].rows.iter().filter(|r| !now.rows.contains(r)).collect();
            assert!(missing.is_empty(), "{what}：「{}」少了或改了 {missing:?}", label(t));
        } else {
            assert_eq!(&now.digest(), d, "{what}：「{}」变了", label(t));
        }
    }
    assert_eq!(one::<i64>(c, "SELECT COUNT(*) FROM settings WHERE key LIKE 'chat_numbers:%'"), 0, "{what}：对话的编号账没清");
    assert!(columns(c, "roles").unwrap().is_empty(), "{what}：旧角色表没删");
    if let Some((prompt, preset)) = &b.role_settings {
        assert_eq!(crate::metadata::setting(c, "chat.prompt").unwrap().as_deref(), Some(prompt.as_str()), "{what}：提示词");
        assert_eq!(crate::gateway::presets::chat_slot(c).as_deref(), Some(preset.as_str()).filter(|p| !p.is_empty()), "{what}：对话预设");
    }
    for t in table_names(c).unwrap().into_iter().chain(NOT_EXPORTED.iter().map(|t| t.to_string())) {
        if KEPT.contains(&t.as_str()) {
            continue;
        }
        assert_eq!(one::<i64>(c, &format!("SELECT COUNT(*) FROM {}", quote(&t))), 0, "{what}：「{}」没清空", label(&t));
    }
    for t in DROPPED {
        assert_eq!(one::<i64>(c, &format!("SELECT COUNT(*) FROM sqlite_master WHERE tbl_name = '{t}'")), 0, "{what}：{t} 和它的索引应该删了");
    }
    assert_eq!(schema(c), schema(&db::tests::memory_db()), "{what}：表结构和新库不一样");
}

/// 清库以后照常用：新建一条文献、原文层收一份材料、开一段对话（连接上已挂好搜索索引）
fn use_after_reset(c: &Connection) {
    use crate::kb::store::{self as kbs, Material};
    const NOW: &str = "2026-12-12T10:00:00.000Z";
    let id = edit::item_create(c, "book", None).unwrap();
    edit::item_update(c, id, &ItemPatch { fields: [("title".to_string(), "清库以后的第一本".to_string())].into(), ..Default::default() }).unwrap();
    kbs::material_add(c, &Material { kind: "full".into(), title: "一段原文".into(), body: "分工受市场范围限制。".into(), ..Default::default() }, NOW).unwrap();
    let conv = crate::chat::store::create(c, "清库以后问一句", NOW).unwrap();
    crate::chat::store::add_message(c, &conv, "you", &serde_json::json!({ "text": "分工和市场" }), NOW).unwrap();
    exercise(c);
    assert_eq!(crate::search::query(c, "清库以后的第一本").unwrap().map_or(0, |m| m.len()), 1, "新文献搜得到");
    for (t, n) in [("items", 1), ("knowledge_bases", 1), ("kb_materials", 1), ("conversations", 1), ("messages", 1)] {
        assert_eq!(one::<i64>(c, &format!("SELECT COUNT(*) FROM {t}")), n, "{t}");
    }
}

/// 3.0.0 清库（0033）：合成库投影到第 20、32 版放进数据目录，照正式版那样打开（`AppState::init`）——
/// 先做「清库前」备份（`before-v33`，里面是旧数据）；设置、提示词、签名逐行一样，旧角色设置迁进新键，别的都清空；
/// 搜索索引、PDF 的字跟着清掉；数据目录里的旧文件一个不少；之后照常入库、建知识库、开对话。
#[test]
fn old_libraries_are_reset_keeping_settings() {
    for v in [20, db::RESET_VERSION as usize - 1] {
        let Lib { _dir: dir, paths, c } = rich_library(&format!("tr-reset-{v}"));
        let full = dump(&c).unwrap();
        drop(c);
        // 库换成第 v 版的样子（编号不变，search.db 里还是这些文献）
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", paths.library_db.display()));
        }
        let mut c = db::open(&paths.library_db).unwrap();
        db::upgrade(&mut c, &db::MIGRATIONS[..v], None).unwrap();
        load(&mut c, &maps(&full), false).unwrap();
        let before = before_reset(&c);
        let items = one::<i64>(&c, "SELECT COUNT(*) FROM items");
        let convs = one::<i64>(&c, "SELECT COUNT(*) FROM conversations");
        assert!(items > 0 && convs > 0 && before.kept["settings"].1.rows > 0);
        drop(c);
        // 旧的 pdf-text.db（第 1 版，有一页字）
        let p = Connection::open(&paths.pdf_text_db).unwrap();
        p.execute_batch("CREATE TABLE pages (sha256 TEXT, page INTEGER, text TEXT); INSERT INTO pages VALUES ('s', 1, '旧的字'); PRAGMA user_version = 1;").unwrap();
        drop(p);
        // 数据目录里的旧文件（库、索引、备份以外的）：附件之外，各处再放一份
        for d in ["attachments/ab", "kb/files/ab", "web/ab", "research/sources", "concept/sources", "chat-images", "snapshots/SW000000000000000000000000/trash/1", "runs", "skills/写作"] {
            std::fs::create_dir_all(paths.root.join(d)).unwrap();
            std::fs::write(paths.root.join(d).join("old.txt"), "旧的").unwrap();
        }
        let mut old_files = Vec::new();
        let mut walk = vec![paths.root.clone()];
        while let Some(d) = walk.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p != paths.backups {
                        walk.push(p);
                    }
                } else if !p.file_name().unwrap().to_string_lossy().ends_with(".db") && !p.to_string_lossy().contains(".db-") {
                    old_files.push(p);
                }
            }
        }
        assert!(old_files.iter().filter(|p| p.starts_with(paths.studio().library())).count() > 1, "{old_files:?}");
        assert!(old_files.iter().any(|p| p.starts_with(paths.root.join("attachments"))), "以前的文件库不读也不删");

        let state = crate::AppState::init(paths.clone());
        assert_eq!(state.startup_error(), None);
        let what = format!("第 {v} 版");

        // 清库前的备份：在、能打开、里面是旧数据
        let resets: Vec<_> = backup::list(&paths.backups).unwrap().into_iter().filter(|b| b.label == backup::reset_label()).collect();
        assert_eq!(resets.len(), 1, "{what}：{resets:?}");
        let (snap, from) = backup::open_checked(&backup::resolve(&paths.backups, &resets[0].file_name).unwrap(), db::latest()).unwrap();
        assert_eq!(from, v as i64);
        assert_eq!((one::<i64>(&snap, "SELECT COUNT(*) FROM items"), one::<i64>(&snap, "SELECT COUNT(*) FROM conversations")), (items, convs));
        drop(snap);
        // 在 3.0.0 里恢复它，升上来一样是清过的（反悔要装回 3.0.0 以前的版本再恢复）
        let p = prepare_backup(&paths.backups, &resets[0].file_name).unwrap();
        assert_eq!((p.from_schema, one::<i64>(&p.conn, "SELECT COUNT(*) FROM items")), (v as i64, 0));
        drop(p);

        state
            .with_db(|c| {
                assert_reset(c, &before, &what, true);
                // 派生的：搜索索引重建成空的，PDF 的字整个清掉
                for t in ["search.docs", "search.kb_fts", "search.pdf_fts", "pdftext.pages", "pdftext.files"] {
                    assert_eq!(one::<i64>(c, &format!("SELECT COUNT(*) FROM {t}")), 0, "{what}：{t}");
                }
                assert_eq!(one::<i64>(c, "PRAGMA pdftext.user_version"), 2);
                exercise(c);
                use_after_reset(c);
                Ok(())
            })
            .unwrap();
        let gone: Vec<_> = old_files.iter().filter(|p| !p.exists()).collect();
        assert!(gone.is_empty(), "{what}：旧文件被删了 {gone:?}");
        // 再开一次：不再升级、不再备份
        drop(state);
        let state = crate::AppState::init(paths.clone());
        assert_eq!(state.startup_error(), None);
        assert_eq!(backup::list(&paths.backups).unwrap().iter().filter(|b| b.label.starts_with("before-v")).count(), 1);
        assert_eq!(state.with_db(|c| Ok(one::<i64>(c, "SELECT COUNT(*) FROM items"))).unwrap(), 1, "清库以后入的那一条还在");
        drop(state);
        drop(dir);
    }
}

#[test]
fn every_old_version_upgrades_to_latest() {
    let lib = rich_library("tr-upgrade");
    let full = dump(&lib.c).unwrap();
    for v in 1..db::MIGRATIONS.len() {
        let (mut c, old) = project(&full, v);
        assert!(old.values().map(|t| t.rows.len()).sum::<usize>() > 0);
        if (v as i64) < db::RESET_VERSION {
            // 清库以前的版本：只留设置、提示词、签名和旧角色设置
            let b = before_reset(&c);
            assert_eq!(db::upgrade(&mut c, db::MIGRATIONS, None).unwrap(), db::latest());
            assert_reset(&c, &b, &format!("第 {v} 版"), false);
            crate::search::attach_memory(&c).unwrap();
            exercise(&c);
            use_after_reset(&c);
            continue;
        }
        // 清库以后的版本：仍在的表和列逐行一致，角色设置另测。
        let mut kept = BTreeMap::new();
        for (t, rows) in &old {
            let latest = columns(&lib.c, t).unwrap();
            if latest.is_empty() {
                continue;
            }
            let cols: Vec<_> = rows.columns.iter().filter(|col| latest.contains(col)).cloned().collect();
            kept.insert(t, (dump_table(&c, t, &cols).unwrap(), cols));
        }
        assert_eq!(db::upgrade(&mut c, db::MIGRATIONS, None).unwrap(), db::latest());
        for (t, (before, cols)) in kept {
            assert_eq!(dump_table(&c, t, &cols).unwrap().digest(), before.digest(), "第 {v} 版的「{}」升级后变了", label(t));
        }
        crate::search::attach_memory(&c).unwrap();
        exercise(&c);
    }
}

/// 3.0.0 以前的导出不恢复：冻结的第 32 版（格式版本 1）；格式版本对、数据库版本却在清库以前的也一样（导出自检就过不了）
#[test]
fn exports_from_before_the_reset_are_refused() {
    let dir = temp_dir("tr-old-export");
    std::fs::copy(fixtures_dir().join(format!("library-v{}.json", db::RESET_VERSION - 1)), dir.join(JSON_NAME)).unwrap();
    assert!(inspect(&dir, &Studio::new(dir.join("Studio"))).unwrap_err().contains("旧版本"));
    assert!(prepare_export(&dir, None, false).err().unwrap().contains("旧版本"));

    let lib = rich_library("tr-old-export-schema");
    let (old, _) = project(&dump(&lib.c).unwrap(), 3);
    let out = lib._dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let e = export(&snapshot(&old).unwrap(), &lib.paths.studio(), &out, "0.1.0-old").err().unwrap();
    assert!(e.contains("旧版本"), "{e}");
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0, "没有留下半成品");
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// 冻结的样本库：每个版本结束时用当时的代码生成（`freeze_fixture`），以后的版本都要能升级它。
/// 清库以前的（3.0.0 以前的导出）不恢复，当作那一版的库升上来：清库；清库以后的照常恢复、升级。
#[test]
fn frozen_fixtures_upgrade_to_latest() {
    let mut seen = 0;
    for e in std::fs::read_dir(fixtures_dir()).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let Some(v) = name.strip_prefix("library-v").and_then(|n| n.strip_suffix(".json")) else { continue };
        let v: i64 = v.parse().unwrap();
        let dir = temp_dir(&format!("tr-frozen-{v}"));
        std::fs::copy(&path, dir.join(JSON_NAME)).unwrap();
        seen += 1;
        if v < db::RESET_VERSION {
            let e = prepare_export(&dir, None, false).err().unwrap();
            assert!(e.contains("旧版本"), "{name}：{e}");
            let env = frozen(&path);
            assert_eq!(env.schema_version, v);
            let mut c = Connection::open_in_memory().unwrap();
            db::configure(&c).unwrap();
            db::upgrade(&mut c, &db::MIGRATIONS[..v as usize], None).unwrap();
            load(&mut c, &env.tables, true).unwrap();
            let b = before_reset(&c);
            assert_eq!(db::upgrade(&mut c, db::MIGRATIONS, None).unwrap(), db::latest());
            assert_reset(&c, &b, &name, false);
            crate::search::attach_memory(&c).unwrap();
            exercise(&c);
            use_after_reset(&c);
            continue;
        }
        // 3.0.0 开发中冻的样本是格式版本 2（还带 data/）：照旧拒收；换成发布版的导出格式再试升级
        let text = std::fs::read_to_string(dir.join(JSON_NAME)).unwrap();
        let old = format!("\"formatVersion\": {},", FORMAT_VERSION - 1);
        if text.contains(&old) {
            assert!(prepare_export(&dir, None, false).err().unwrap().contains("旧版本"), "{name}");
            std::fs::write(dir.join(JSON_NAME), text.replacen(&old, &format!("\"formatVersion\": {FORMAT_VERSION},"), 1)).unwrap();
        }
        let p = prepare_export(&dir, None, false).unwrap_or_else(|e| panic!("{name}：{e}"));
        assert_eq!(p.from_schema, v);
        assert!(p.checks.iter().all(|c| c.ok));
        let (paths, mut live) = new_lib(&dir.join("data"));
        apply(&mut live, &paths.studio(), p, None).unwrap();
        assert_eq!(db::user_version(&live).unwrap(), db::latest());
        exercise(&live);
        use crate::gateway::presets;
        presets::on_startup(&live);
        let setup = presets::load_in(&live).unwrap();
        assert!(setup.preset(presets::DAILY).is_some(), "{name}");
        let raw = crate::metadata::setting(&live, presets::DEFS_KEY).unwrap().unwrap();
        assert_eq!(serde_json::from_str::<Vec<crate::gateway::catalog::ModelDef>>(&raw).unwrap(), setup.defs, "{name}");
    }
    assert!(seen >= 1, "fixtures/ 里至少要有一份样本库");
}

/// 把当前版本的合成库存成样本库（新增 migration 之前跑一次，提交生成的文件）：
/// `cargo test -p pith freeze_fixture -- --ignored`
#[test]
#[ignore]
fn freeze_fixture() {
    let lib = rich_library("tr-freeze");
    // 加 migration 的那一轮忘了先冻的：`PITH_FREEZE_SCHEMA=<版本>` 把合成库投影到那一版再冻
    let v = std::env::var("PITH_FREEZE_SCHEMA").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(db::latest() as usize);
    let path = fixtures_dir().join(format!("library-v{v}.json"));
    assert!(!path.exists(), "{} 已存在：用过的样本库不改", path.display());
    let (at, _) = project(&dump(&lib.c).unwrap(), v);
    let out = lib._dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let r = export(&snapshot(&at).unwrap(), &lib.paths.studio(), &out, env!("CARGO_PKG_VERSION")).unwrap();
    // 临时目录的路径换成固定的占位（不把本机路径写进仓库），摘要随之重算
    // （真身、写法两种都换：macOS 的临时目录真身在 /private 下面）
    let base = lib._dir.to_string_lossy().into_owned();
    let real = lib._dir.canonicalize().unwrap().to_string_lossy().into_owned();
    let text = std::fs::read_to_string(Path::new(&r.path).join(JSON_NAME)).unwrap().replace(&real, "/fixture").replace(&base, "/fixture");
    let dir = temp_dir("tr-freeze-check");
    std::fs::write(dir.join(JSON_NAME), &text).unwrap();
    let env = read_envelope(&dir).unwrap();
    let mut c = Connection::open_in_memory().unwrap();
    db::upgrade(&mut c, &db::MIGRATIONS[..v], None).unwrap();
    let written = load(&mut c, &env.tables, true).unwrap();
    // 保持一行一条记录的排版：只替换 digests 那一行
    let line = format!("\"digests\": {},", serde_json::to_string(&digests(&written)).unwrap());
    let fixed = text.lines().map(|l| if l.starts_with("\"digests\": ") { line.clone() } else { l.to_string() }).collect::<Vec<_>>().join("\n") + "\n";
    std::fs::create_dir_all(fixtures_dir()).unwrap();
    std::fs::write(&path, fixed).unwrap();
    println!("已写出 {}", path.display());
}

// ---------------- 从备份恢复（只测 transfer 这一层；整个流程在 lib.rs 的测试里） ----------------

#[test]
fn restore_keeps_current_remote_auth_or_its_absence() {
    let lib = rich_library("tr-remote-auth");
    metadata::put_setting(&lib.c, AUTH, Some("旧授权")).unwrap();
    let name = "library-20260101-080000-manual.db";
    let backups = &lib.paths.backups;
    lib.c.execute("VACUUM INTO ?1", [backups.join(name).to_str().unwrap()]).unwrap();
    let export = export_of(&lib, &lib._dir.join("out"));
    let other = temp_dir("tr-remote-auth-target");
    let (_, mut live) = new_lib(&other.join("data"));
    let studio = Studio::new(other.join("Studio"));
    for current in [Some("当前授权"), None] {
        metadata::put_setting(&live, AUTH, current).unwrap();
        let p = prepare_backup(backups, name).unwrap();
        apply(&mut live, &studio, p, None).unwrap();
        assert_eq!(metadata::setting(&live, AUTH).unwrap().as_deref(), current);
        let p = prepare_export(Path::new(&export.path), Some(&studio), false).unwrap();
        apply(&mut live, &studio, p, None).unwrap();
        assert_eq!(metadata::setting(&live, AUTH).unwrap().as_deref(), current);
    }
}

#[test]
fn backups_are_checked_before_restore() {
    let lib = rich_library("tr-backup-check");
    let b = &lib.paths.backups;
    // 第 2 版的旧备份：恢复时升到最新
    let (old, _) = project(&dump(&lib.c).unwrap(), 2);
    let name = "library-20260101-080000-manual.db";
    old.execute("VACUUM INTO ?1", [b.join(name).to_str().unwrap()]).unwrap();
    let p = prepare_backup(b, name).unwrap();
    assert_eq!(p.from_schema, 2);
    assert_eq!(db::user_version(&p.conn).unwrap(), db::latest());

    // 比 App 新、不是数据库、不是我们的库、名字不对 / 路径穿越：都拒绝
    let newer = "library-20260102-080000-manual.db";
    let c = Connection::open(b.join(newer)).unwrap();
    c.pragma_update(None, "user_version", db::latest() + 1).unwrap();
    c.execute_batch("CREATE TABLE items (x); CREATE TABLE attachments (x); CREATE TABLE files (x);").unwrap();
    drop(c);
    assert!(prepare_backup(b, newer).err().unwrap().contains("比这个 App 新"));
    std::fs::write(b.join("library-20260103-080000-manual.db"), b"not a database").unwrap();
    assert!(prepare_backup(b, "library-20260103-080000-manual.db").err().unwrap().contains("不能用"));
    let foreign = "library-20260104-080000-manual.db";
    let c = Connection::open(b.join(foreign)).unwrap();
    c.execute_batch("PRAGMA user_version = 3; CREATE TABLE notes (x);").unwrap();
    drop(c);
    assert!(prepare_backup(b, foreign).err().unwrap().contains("不是 Pith 的文献库"));
    for bad in ["../library.db", "library.db", "library-20260101-080000-manual.db/../x"] {
        assert!(prepare_backup(b, bad).is_err(), "{bad}");
    }
    assert!(prepare_backup(b, "library-20991231-080000-manual.db").err().unwrap().contains("找不到"));
}

/// 真实副本（只读）：导入到临时目录 → 整库导出（含自检）→ 恢复到另一个临时库 → 每张表逐行一致、文件都在。只打印汇总数字。
/// `ZOTERO_COPY_DIR=~/Documents/Sandbox/zotero-copy cargo test -p pith real_copy_export -- --ignored --nocapture`
#[test]
#[ignore]
fn real_copy_export() {
    let src = PathBuf::from(std::env::var("ZOTERO_COPY_DIR").expect("请设置 ZOTERO_COPY_DIR"));
    let home = std::env::var("HOME").unwrap_or_default();
    assert!(!src.starts_with(Path::new(&home).join("Zotero")), "不能直接读 ~/Zotero，请用副本");
    let dir = temp_dir("tr-real");
    let (paths, c) = new_lib(&dir.join("data"));
    crate::import::zotero::run(&c, &paths, &src, &crate::import::zotero::Options::default()).unwrap();
    let before = dump(&c).unwrap();
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let t = std::time::Instant::now();
    let r = export(&snapshot(&c).unwrap(), &paths.studio(), &out, "real").unwrap();
    let export_secs = t.elapsed().as_secs_f64();
    let json_kb = std::fs::metadata(Path::new(&r.path).join(JSON_NAME)).unwrap().len() / 1024;

    let (paths2, mut live) = new_lib(&dir.join("data2"));
    let t = std::time::Instant::now();
    let p = prepare_export(Path::new(&r.path), Some(&paths2.studio()), false).unwrap();
    let report = apply(&mut live, &paths2.studio(), p, None).unwrap();
    let restore_secs = t.elapsed().as_secs_f64();
    let after = dump(&live).unwrap();
    let same = before.iter().filter(|(t, rows)| after.get(*t).is_some_and(|a| a.rows == rows.rows)).count();
    exercise(&live);
    let rows: usize = before.values().map(|t| t.rows.len()).sum();
    println!(
        "文献 {} / 附件 {} / 笔记 {} / 标注 {} / 集合 {} / 文件 {} 个（{:.1} MB）；共 {} 张表 {rows} 行",
        r.counts.items,
        r.counts.attachments,
        r.counts.notes,
        r.counts.annotations,
        r.counts.collections,
        r.counts.files,
        r.counts.bytes as f64 / 1_048_576.0,
        before.len()
    );
    println!("导出 {export_secs:.1} 秒（library.json {json_kb} KB，自检 {} 类全部一致，缺文件 {}）", r.checks.len(), r.missing_files.len());
    println!("恢复 {restore_secs:.1} 秒：核对 {} 类{}，逐行一致的表 {same} / {}，复制文件 {}，缺文件 {}", report.checks.len(), if report.checks.iter().all(|c| c.ok) { "全部一致" } else { "有不一致" }, before.len(), report.files_copied, report.missing_files);
    assert_eq!(same, before.len());
    assert_eq!(report.missing_files, 0);
}


#[test]
fn manifest_refuses_decks_and_hidden_paths() {
    let dir = crate::db::tests::temp_dir("transfer-deck-manifest");
    for path in ["Decks/稿/稿-v1.pptx", "decks/稿/稿-v1.pptx", "Sources/.pith/稿.pptx", ".pith/稿.pptx"] {
        let files = vec![StudioFile { path: path.into(), sha256: "a".repeat(64), size: 1 }];
        std::fs::write(dir.join(FILES_JSON), serde_json::to_vec(&files).unwrap()).unwrap();
        assert!(manifest(&dir).is_err(), "{path}");
    }
}

/// 恢复原件：路径上已有的文件夹是软链接就不放，不写到 Studio 外面
#[test]
fn restored_originals_never_follow_a_symlinked_folder() {
    let dir = temp_dir("transfer-put-back-symlink");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let src = dir.join("export.pdf");
    std::fs::write(&src, "%PDF restore").unwrap();
    let (sha, _) = zotero_import::util::hash_file(&src).unwrap();
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, studio.library().join("7")).unwrap();
    let f = StudioFile { path: "Library/7/a.pdf".into(), sha256: sha.clone(), size: 12 };
    assert!(put_back(&studio, &src, &f).is_err());
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    let ok = StudioFile { path: "Library/8/a.pdf".into(), sha256: sha, size: 12 };
    assert_eq!(put_back(&studio, &src, &ok).unwrap(), Some(true));
    assert!(studio.library().join("8").symlink_metadata().unwrap().is_dir());
}

/// 没放成的原件不留这次新建的空文件夹；本来就在的、里面有东西的不动
#[test]
fn a_failed_restore_leaves_no_new_empty_folders() {
    let dir = temp_dir("transfer-put-back-empty");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let src = dir.join("export.pdf");
    std::fs::write(&src, "%PDF broken").unwrap();
    let bad = |path: &str| StudioFile { path: path.into(), sha256: "a".repeat(64), size: 11 };
    assert!(put_back(&studio, &src, &bad("Library/7/images/a.pdf")).is_err());
    assert!(!studio.library().join("7").exists(), "这次建的两级都清掉");
    assert!(studio.library().is_dir());
    // 本来就在的空文件夹留着，只清它下面这次建的
    std::fs::create_dir(studio.library().join("8")).unwrap();
    assert!(put_back(&studio, &src, &bad("Library/8/images/a.pdf")).is_err());
    assert_eq!(std::fs::read_dir(studio.library().join("8")).unwrap().count(), 0);
    // 中途哪一级不是实际文件夹：前面几级这次建的也清掉
    std::fs::write(studio.sources().join("网页"), "文件").unwrap();
    assert!(put_back(&studio, &src, &bad("Sources/网页/图/a.png")).is_err());
    assert_eq!(std::fs::read_to_string(studio.sources().join("网页")).unwrap(), "文件");
    // 目标已在、内容不同：不覆盖，什么都不建
    std::fs::create_dir(studio.library().join("9")).unwrap();
    std::fs::write(studio.library().join("9/a.pdf"), "站主的").unwrap();
    assert_eq!(put_back(&studio, &src, &bad("Library/9/a.pdf")).unwrap(), None);
    assert_eq!(std::fs::read_to_string(studio.library().join("9/a.pdf")).unwrap(), "站主的");
}

/// 0042 重建 tags、creators（AUTOINCREMENT）：编号、标签挂在哪、作者原样；删了编号最大的再加，不重用；没收的 MCP 撤销步作废
#[test]
fn tag_and_creator_ids_survive_the_rebuild() {
    let lib = rich_library("tr-stable-ids");
    let (mut c, _) = project(&dump(&lib.c).unwrap(), 41);
    let item: i64 = one(&c, "SELECT id FROM items ORDER BY id LIMIT 1");
    c.execute_batch(&format!(
        "INSERT INTO tags (id, name) VALUES (700, '自动的'); INSERT INTO item_tags VALUES ({item}, 700, 'automatic');
         INSERT INTO library_steps (label, forward, caller, at) VALUES ('Claude · 去标签', x'00', 'Claude', '2026-12-25T00:00:00.000Z');"
    ))
    .unwrap();
    const TABLES: [&str; 6] = ["tags", "creators", "item_tags", "attachment_tags", "note_tags", "annotation_tags"];
    let rows = |c: &Connection| {
        let all = dump(c).unwrap();
        TABLES.map(|t| all[t].rows.clone())
    };
    let before = rows(&c);
    assert!(before.iter().take(3).all(|r| !r.is_empty()));
    db::upgrade(&mut c, db::MIGRATIONS, None).unwrap();
    assert_eq!(rows(&c), before);
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM library_steps"), 0);
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM sqlite_temp_master"), 0);
    assert_eq!(one::<i64>(&c, "SELECT COUNT(*) FROM pragma_foreign_key_check"), 0);
    for (t, add) in [("tags", "INSERT INTO tags (name) VALUES ('又一个')".to_string()), ("creators", format!("INSERT INTO creators (item_id, role, position) VALUES ({item}, 'author', 999)"))] {
        let sql: String = one(&c, &format!("SELECT sql FROM sqlite_master WHERE name = '{t}'"));
        assert!(sql.contains("AUTOINCREMENT") && sql.contains("STRICT"), "{sql}");
        let max: i64 = one(&c, &format!("SELECT MAX(id) FROM {t}"));
        c.execute(&format!("DELETE FROM {t} WHERE id = {max}"), []).unwrap();
        c.execute(&add, []).unwrap();
        assert!(one::<i64>(&c, &format!("SELECT MAX(id) FROM {t}")) > max, "{t}");
    }
}

/// 整库导出再恢复：删掉过的最大编号也不重用
#[test]
fn restored_libraries_do_not_reuse_tag_ids() {
    let lib = rich_library("tr-sequences");
    lib.c.execute_batch("INSERT INTO tags (id, name) VALUES (900, '删掉的'); DELETE FROM tags WHERE id = 900;").unwrap();
    let out = lib._dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let r = export(&snapshot(&lib.c).unwrap(), &lib.paths.studio(), &out, "test").unwrap();
    let p = prepare_export(Path::new(&r.path), None, false).unwrap();
    p.conn.execute("INSERT INTO tags (name) VALUES ('新的')", []).unwrap();
    assert!(one::<i64>(&p.conn, "SELECT id FROM tags WHERE name = '新的'") > 900);
}
