//! 打开数据库与升级（migration）。
//! 规则：migration 只追加、用过的永不修改；版本 1..=N 连续；版本号存在 `PRAGMA user_version`。
//! 升级前自动备份；数据库比 App 新就拒绝打开（防止旧版覆盖新数据）。

use crate::backup;
use rusqlite::Connection;
use std::path::Path;

pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration { version: 1, name: "library", sql: include_str!("../migrations/0001_library.sql") },
    Migration { version: 2, name: "import", sql: include_str!("../migrations/0002_import.sql") },
    Migration { version: 3, name: "manage", sql: include_str!("../migrations/0003_manage.sql") },
    Migration { version: 4, name: "reader", sql: include_str!("../migrations/0004_reader.sql") },
    Migration { version: 5, name: "metadata", sql: include_str!("../migrations/0005_metadata.sql") },
    Migration { version: 6, name: "research", sql: include_str!("../migrations/0006_research.sql") },
    Migration { version: 7, name: "research_fetch", sql: include_str!("../migrations/0007_research_fetch.sql") },
    Migration { version: 8, name: "concept", sql: include_str!("../migrations/0008_concept.sql") },
    Migration { version: 9, name: "alignment", sql: include_str!("../migrations/0009_alignment.sql") },
    Migration { version: 10, name: "chat", sql: include_str!("../migrations/0010_chat.sql") },
    Migration { version: 11, name: "passages", sql: include_str!("../migrations/0011_passages.sql") },
    Migration { version: 12, name: "web", sql: include_str!("../migrations/0012_web.sql") },
    Migration { version: 13, name: "pdf_pages", sql: include_str!("../migrations/0013_pdf_pages.sql") },
    Migration { version: 14, name: "passage_pdf", sql: include_str!("../migrations/0014_passage_pdf.sql") },
    Migration { version: 15, name: "signatures", sql: include_str!("../migrations/0015_signatures.sql") },
    Migration { version: 16, name: "web_engine", sql: include_str!("../migrations/0016_web_engine.sql") },
    Migration { version: 17, name: "kb_files", sql: include_str!("../migrations/0017_kb_files.sql") },
    Migration { version: 18, name: "kb_images", sql: include_str!("../migrations/0018_kb_images.sql") },
    Migration { version: 19, name: "kb_folders", sql: include_str!("../migrations/0019_kb_folders.sql") },
    Migration { version: 20, name: "projects", sql: include_str!("../migrations/0020_projects.sql") },
    Migration { version: 21, name: "project_tasks", sql: include_str!("../migrations/0021_project_tasks.sql") },
    Migration { version: 22, name: "passage_ids", sql: include_str!("../migrations/0022_passage_ids.sql") },
    Migration { version: 23, name: "chat_asks", sql: include_str!("../migrations/0023_chat_asks.sql") },
    Migration { version: 24, name: "prompts", sql: include_str!("../migrations/0024_prompts.sql") },
    Migration { version: 25, name: "chat_loop", sql: include_str!("../migrations/0025_chat_loop.sql") },
    Migration { version: 26, name: "role_avatar", sql: include_str!("../migrations/0026_role_avatar.sql") },
    Migration { version: 27, name: "chat_tasks", sql: include_str!("../migrations/0027_chat_tasks.sql") },
    Migration { version: 28, name: "conversation_preset", sql: include_str!("../migrations/0028_conversation_preset.sql") },
    Migration { version: 29, name: "reports", sql: include_str!("../migrations/0029_reports.sql") },
    Migration { version: 30, name: "intake", sql: include_str!("../migrations/0030_intake.sql") },
    Migration { version: 31, name: "task_origin", sql: include_str!("../migrations/0031_task_origin.sql") },
    Migration { version: 32, name: "drop_research", sql: include_str!("../migrations/0032_drop_research.sql") },
    Migration { version: 33, name: "reset", sql: include_str!("../migrations/0033_reset.sql") },
    Migration { version: 34, name: "studio_library", sql: include_str!("../migrations/0034_studio_library.sql") },
    Migration { version: 35, name: "studio_sources", sql: include_str!("../migrations/0035_studio_sources.sql") },
    Migration { version: 36, name: "pith_tools", sql: include_str!("../migrations/0036_pith_tools.sql") },
    Migration { version: 37, name: "drop_roles", sql: include_str!("../migrations/0037_drop_roles.sql") },
    Migration { version: 38, name: "source_layer", sql: include_str!("../migrations/0038_source_layer.sql") },
    Migration { version: 39, name: "openalex", sql: include_str!("../migrations/0039_openalex.sql") },
    Migration { version: 40, name: "library_steps", sql: include_str!("../migrations/0040_library_steps.sql") },
    Migration { version: 41, name: "local_reader_states", sql: include_str!("../migrations/0041_local_reader_states.sql") },
    Migration { version: 42, name: "stable_row_ids", sql: include_str!("../migrations/0042_stable_row_ids.sql") },
];

/// 3.0.0 清库的那一版（0033）：比它旧的库升上来只留设置、提示词、签名和旧角色设置；它的升级前备份永不自动删（`backup`）
pub const RESET_VERSION: i64 = 33;

pub fn latest() -> i64 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

pub fn open(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| format!("无法打开数据库：{e}"))?;
    configure(&conn)?;
    Ok(conn)
}

pub fn configure(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "PRAGMA busy_timeout = 5000;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;",
    )
    .map_err(|e| e.to_string())
}

pub fn user_version(conn: &Connection) -> Result<i64, String> {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())
}

pub(crate) fn newer_version(current: i64, latest: i64) -> String {
    format!("数据库版本（{current}）比这个 App 支持的版本（{latest}）新。请用新版 App 打开，不要用旧版覆盖数据。")
}

/// 执行未应用的 migration，返回升级后的版本。已有数据（版本 > 0）时先备份到 `backups_dir`。
pub fn migrate(conn: &mut Connection, migrations: &[Migration], backups_dir: &Path) -> Result<i64, String> {
    upgrade(conn, migrations, Some(backups_dir))
}

/// 同 `migrate`；`backups_dir` 为 None 时不做升级前备份（恢复用的临时库）。
pub fn upgrade(conn: &mut Connection, migrations: &[Migration], backups_dir: Option<&Path>) -> Result<i64, String> {
    let current = user_version(conn)?;
    let latest = migrations.last().map_or(0, |m| m.version);
    if current > latest {
        return Err(newer_version(current, latest));
    }
    let pending: Vec<&Migration> = migrations.iter().filter(|m| m.version > current).collect();
    let Some(first) = pending.first() else {
        return Ok(current);
    };
    if let Some(dir) = backups_dir.filter(|_| current > 0) {
        // 这次要跨过清库那一版：备份记成「清库前」（`before-v33`，永不自动删），从哪一版升上来都一样
        let label = if pending.iter().any(|m| m.version == RESET_VERSION) { backup::reset_label() } else { format!("before-v{}", first.version) };
        backup::snapshot(conn, dir, &label)?;
    }
    for m in pending {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(m.sql).map_err(|e| format!("数据库升级 {:04}_{} 失败：{e}", m.version, m.name))?;
        tx.pragma_update(None, "user_version", m.version).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(latest)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    /// $TMPDIR 下的新目录，离开作用域（含 panic）时删除。
    pub struct TempDir(PathBuf);

    impl std::ops::Deref for TempDir {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn temp_dir(name: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("researchlab-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }

    pub fn memory_db() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        configure(&c).unwrap();
        migrate(&mut c, MIGRATIONS, &std::env::temp_dir()).unwrap(); // 新库：不备份
        crate::search::attach_memory(&c).unwrap();
        c
    }

    #[test]
    fn migrations_are_sequential() {
        for (i, m) in MIGRATIONS.iter().enumerate() {
            assert_eq!(m.version, i as i64 + 1, "{} 编号不连续", m.name);
            assert!(!m.sql.trim().is_empty());
        }
    }

    #[test]
    fn fresh_db_migrates_without_backup() {
        let dir = temp_dir("fresh");
        let mut c = open(&dir.join("library.db")).unwrap();
        assert_eq!(migrate(&mut c, MIGRATIONS, &dir.join("backups")).unwrap(), latest());
        assert_eq!(user_version(&c).unwrap(), latest());
        assert!(!dir.join("backups").exists());
        assert_eq!(migrate(&mut c, MIGRATIONS, &dir.join("backups")).unwrap(), latest(), "重复执行不出错");
    }

    #[test]
    fn schema_has_all_tables_strict_with_foreign_keys() {
        let c = memory_db();
        let tables: Vec<(String, String)> = c
            .prepare("SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let names: Vec<&str> = tables.iter().map(|(n, _)| n.as_str()).collect();
        for t in [
            "items", "item_fields", "creators", "item_relations", "collections", "collection_items", "tags", "item_tags", "files", "attachments", "notes",
            "annotations", "import_runs", "settings", "attachment_tags", "note_tags", "annotation_tags", "collection_attachments", "collection_notes",
            "duplicate_dismissals", "reader_states", "metadata_lookups",
            // v0.4 文本层（0008）
            "concept_texts", "concept_units", "concept_paragraphs", "concept_alignments",
            // v0.5 全书对齐（0009）
            "concept_aligned_pairs",
            // 1.0.2 对话、角色、知识库（0010）
            "conversations", "messages", "knowledge_bases", "kb_materials",
            // 1.1.0 知识库检索（0011）
            "passages",
            // 1.1.0 联网（0012）
            "web_pages", "web_blocks",
            // 1.2.0 签名（0015）
            "signatures",
            // 1.3.0 网页里的图（0016）
            "web_images",
            // 1.3.0 种进知识库的本机文件（0017）、知识库里的图（0018）
            "kb_files", "kb_images",
            // 2.0.0 项目（0020）
            "projects", "project_folders",
            // 2.0.0 等着的 ASK 卡（0023）
            "chat_asks",
            // 2.0.0 提示词库（0024）
            "prompts",
            // 2.0.0 证据账、压缩（0025）
            "chat_evidence", "chat_summaries",
            // 2.0.0 文献入库（0030）
            "library_watch", "import_queue", "field_sources",
            // 3.1.0 本机 MCP（0036）
            "tool_access", "tool_calls", "tool_clients",
            // 3.4.0 OpenAlex 记录（0039）
            "item_openalex",
            // 3.4.0 本机 MCP 的撤销步（0040）
            "library_steps",
            "local_reader_states",
        ] {
            assert!(names.contains(&t), "缺表 {t}");
        }
        // 旧事实调查的九张表 0032 删了；概念研究、v0.4 的对齐段落、报告、后台的活、交接单 0033 删了；角色 0037、几个知识库 0038 删了
        assert!(!names.iter().any(|n| n.starts_with("research_")));
        for gone in ["concept_runs", "concept_steps", "concept_cards", "concept_sentences", "concept_anchors", "concept_relations", "concept_sources", "concept_rejected", "concept_aligned", "reports", "report_versions", "chat_tasks", "project_tasks", "roles", "kb_members", "kb_folders"] {
            assert!(!names.contains(&gone), "{gone} 应该删了");
        }
        assert_eq!(names.len(), 53);
        assert!(tables.iter().all(|(_, sql)| sql.trim_end().ends_with("STRICT")), "全部是 STRICT 表");
        // 外键生效：不存在的条目不能挂作者
        let bad = c.execute("INSERT INTO creators (item_id, role, position) VALUES (999, 'author', 0)", []);
        assert!(bad.is_err());
        // STRICT 生效：整数列不收文本
        let bad = c.execute("INSERT INTO items (uid, item_type, year, created_at, updated_at) VALUES ('x', 'book', 'abc', 't', 't')", []);
        assert!(bad.is_err());
    }

    #[test]
    fn upgrade_backs_up_first() {
        let dir = temp_dir("upgrade");
        let backups = dir.join("backups");
        let v1 = [Migration { version: 1, name: "a", sql: "CREATE TABLE a (x INTEGER) STRICT; INSERT INTO a VALUES (7);" }];
        let v2 = [Migration { version: 1, name: "a", sql: v1[0].sql }, Migration { version: 2, name: "b", sql: "CREATE TABLE b (y TEXT) STRICT;" }];
        let mut c = open(&dir.join("library.db")).unwrap();
        migrate(&mut c, &v1, &backups).unwrap();
        assert_eq!(migrate(&mut c, &v2, &backups).unwrap(), 2);
        let files: Vec<_> = std::fs::read_dir(&backups).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        assert!(files[0].to_str().unwrap().ends_with("-before-v2.db"));
        let snap = Connection::open(&files[0]).unwrap();
        assert_eq!(user_version(&snap).unwrap(), 1);
        let x: i64 = snap.query_row("SELECT x FROM a", [], |r| r.get(0)).unwrap();
        assert_eq!(x, 7);
    }

    #[test]
    fn upgrade_to_pith_tools_preserves_settings_and_backs_up_v35() {
        let dir = temp_dir("pith-tools-upgrade");
        let backups = dir.join("backups");
        let mut c = open(&dir.join("library.db")).unwrap();
        migrate(&mut c, &MIGRATIONS[..35], &backups).unwrap();
        crate::metadata::put_setting(&c, "test", Some("旧设置")).unwrap();
        assert_eq!(migrate(&mut c, MIGRATIONS, &backups).unwrap(), latest());
        assert_eq!(crate::metadata::setting(&c, "test").unwrap().as_deref(), Some("旧设置"));
        for table in ["tool_access", "tool_calls", "tool_clients"] {
            assert_eq!(c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        }
        let files: Vec<_> = std::fs::read_dir(&backups).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        let snap = Connection::open(&files[0]).unwrap();
        assert_eq!(user_version(&snap).unwrap(), 35);
        assert!(!crate::transfer::table_names(&snap).unwrap().iter().any(|name| name.starts_with("tool_")));
    }

    #[test]
    fn v36_role_settings_upgrade() {
        use crate::chat::store;
        use crate::gateway::presets::{self, Slot};
        use crate::metadata::{put_setting, setting};

        let custom = "  先问出处。\n再给结论。  ";
        let cases = std::iter::once((custom, "ember", custom, "ember")).chain(
            store::RETIRED_DEFAULT_PROMPTS.into_iter().map(|prompt| (prompt, "", store::DEFAULT_PROMPT, presets::DAILY)),
        );
        for (prompt, model, expected_prompt, expected_preset) in cases {
            let dir = temp_dir("v36-role-settings");
            let backups = dir.join("backups");
            let mut c = open(&dir.join("library.db")).unwrap();
            migrate(&mut c, &MIGRATIONS[..36], &backups).unwrap();
            c.execute(
                "INSERT INTO roles (uid, name, mark, prompt, model, created_at, updated_at) VALUES ('pith', '旧角色', '研', ?1, ?2, 't', 't')",
                [prompt, model],
            ).unwrap();
            if model.is_empty() {
                put_setting(&c, presets::SLOTS_KEY, Some(r#"{"chat":"qwen","format":"fable"}"#)).unwrap();
            }
            let conv = store::create(&c, "现有对话", "t").unwrap();
            store::add_message(&c, &conv, store::ASSISTANT, &serde_json::json!({"paragraphs":["旧回答"]}), "t").unwrap();

            assert_eq!(migrate(&mut c, MIGRATIONS, &backups).unwrap(), latest());
            assert_eq!(setting(&c, store::PROMPT_KEY).unwrap().as_deref(), Some(prompt));
            assert_eq!(store::chat_prompt(&c).unwrap(), expected_prompt);
            let slots: serde_json::Value = serde_json::from_str(&setting(&c, presets::SLOTS_KEY).unwrap().unwrap()).unwrap();
            assert_eq!(slots["chat"].as_str(), Some(model).filter(|id| !id.is_empty()));
            if model.is_empty() {
                assert_eq!(slots["format"], "fable");
            }
            assert_eq!(presets::load_in(&c).unwrap().slots[&Slot::Chat], expected_preset);
            let chat = store::get(&c, &conv).unwrap();
            assert_eq!(chat.preset_effective, expected_preset);
            assert_eq!(chat.messages[0].author, "pith");
            assert!(crate::transfer::columns(&c, "roles").unwrap().is_empty());
            for (table, column) in [("conversations", "role_uid"), ("projects", "preset"), ("projects", "suggest_handoff"), ("web_pages", "via")] {
                assert!(!crate::transfer::columns(&c, table).unwrap().iter().any(|col| col == column), "{table}.{column}");
            }
            assert!(backup::list(&backups).unwrap().iter().any(|b| b.label == "before-v37"));
        }
    }

    /// 0038：几个知识库并成一层原文。旧的回答、笔记、摘录和对话里存的删掉；原文留着、段落编号不变；
    /// 多余的库、成员表、文件夹表、对话和项目勾的库、阶段、1.1.0 的迁移标记都拿掉
    #[test]
    fn v37_source_layer_upgrade() {
        let dir = temp_dir("v37-source-layer");
        let backups = dir.join("backups");
        let mut c = open(&dir.join("library.db")).unwrap();
        migrate(&mut c, &MIGRATIONS[..37], &backups).unwrap();
        c.execute_batch(
            "INSERT INTO knowledge_bases (id, uid, name, note, created_at, updated_at) VALUES (1, 'K1', '分工', '旧说明', 't', 't'), (2, 'K2', '暂存箱', '', 't', 't');
             INSERT INTO conversations (id, uid, title, kbs, created_at, updated_at) VALUES (1, 'C1', '旧对话', '[\"K1\",\"K2\"]', 't', 't');
             INSERT INTO projects (uid, name, slug, root, kbs, created_at, updated_at) VALUES ('J1', '旧项目', 'old', '/p', '[\"K1\"]', 't', 't');
             INSERT INTO kb_materials (id, uid, kb_id, kind, title, stage, source_kind, source_ref, conversation_id, created_at, tended_at) VALUES
               (1, 'M1', 2, 'full', '国富论', 2, 'concept_text', 'T1', NULL, 't', 't'),
               (2, 'M2', 1, 'web', '一页网页', 1, 'web_page', '7', NULL, 't', 't'),
               (3, 'M3', 1, 'answer', '旧回答', 0, 'conversation', 'C1', 1, 't', 't'),
               (4, 'M4', 1, 'note', '旧笔记', 0, NULL, NULL, NULL, 't', 't'),
               (5, 'M5', 2, 'excerpt', '旧摘录', 0, NULL, NULL, NULL, 't', 't'),
               (6, 'M6', 1, 'file', '对话里存的', 0, 'conversation', 'C1', 1, 't', 't');
             INSERT INTO kb_members (kb_id, material_id, added_at) VALUES (2, 1, 't'), (1, 1, 't'), (1, 2, 't'), (1, 3, 't');
             INSERT INTO passages (id, material_id, seq, text) VALUES (11, 1, 0, '分工'), (13, 2, 0, '网页'), (14, 3, 0, '回答'), (15, 4, 0, '笔记');
             INSERT INTO passages (id, material_id, seq, text, page, pdf_page) VALUES (12, 1, 1, '市场', 'iv', 6);
             INSERT INTO kb_images (id, material_id, passage_id, seq, src, caption, sha256, ext) VALUES
               (21, 1, 12, 0, 'a.png', '留着的图', 'aa', 'png'),
               (22, 3, 14, 0, 'b.png', '旧回答的图', 'bb', 'png');
             INSERT INTO kb_folders (path, kb, added_at) VALUES ('/x', 'K1', 't');
             INSERT INTO settings (key, value) VALUES ('kb.v11', '1'), ('kb.inbox', 'K2'), ('keep', '留着');",
        )
        .unwrap();
        assert_eq!(migrate(&mut c, MIGRATIONS, &backups).unwrap(), latest());
        let ids = |sql: &str| -> Vec<i64> { c.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect() };
        assert_eq!(ids("SELECT id FROM kb_materials ORDER BY id"), [1, 2], "回答、笔记、摘录、对话里存的都删了");
        assert_eq!(ids("SELECT id FROM passages ORDER BY id"), [11, 12, 13], "原文的段落编号不变");
        // 同一个 [P12] 还是原来的字、页码和图；删掉的材料的图跟着删
        let p = crate::kb::passages::get(&c, 12).unwrap().unwrap();
        assert_eq!((p.text.as_str(), p.page.as_deref(), p.pdf_page), ("市场", Some("iv"), Some(6)));
        let pics = crate::kb::images::of_material(&c, 1).unwrap();
        assert_eq!(pics.iter().map(|(at, pic)| (*at, pic.id, pic.caption.as_str())).collect::<Vec<_>>(), [(Some(12), 21, "留着的图")]);
        assert_eq!(ids("SELECT id FROM kb_images"), [21]);
        assert_eq!(ids("SELECT id FROM knowledge_bases"), [1], "只剩一层");
        assert_eq!(ids("SELECT DISTINCT kb_id FROM kb_materials"), [1]);
        let (name, note): (String, String) = c.query_row("SELECT name, note FROM knowledge_bases", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((name.as_str(), note.as_str()), ("原文", ""));
        let tables = crate::transfer::table_names(&c).unwrap();
        assert!(!tables.iter().any(|t| t == "kb_members" || t == "kb_folders"));
        for (table, column) in [("conversations", "kbs"), ("projects", "kbs"), ("kb_materials", "stage")] {
            assert!(!crate::transfer::columns(&c, table).unwrap().iter().any(|col| col == column), "{table}.{column}");
        }
        let keys = |k: &str| crate::metadata::setting(&c, k).unwrap();
        assert_eq!((keys("kb.v11"), keys("kb.inbox"), keys("keep").as_deref()), (None, None, Some("留着")));
        let bad: i64 = c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
        assert_eq!(bad, 0, "外键都对得上");
        assert!(backup::list(&backups).unwrap().iter().any(|b| b.label == "before-v38"));
    }

    /// 0039：新增 item_openalex 表；已有文献保留，先做 before-v39 备份；删条目时外键级联删除 OpenAlex 记录
    #[test]
    fn v38_openalex_upgrade_and_cascade() {
        let dir = temp_dir("v38-openalex");
        let backups = dir.join("backups");
        let mut c = open(&dir.join("library.db")).unwrap();
        migrate(&mut c, &MIGRATIONS[..38], &backups).unwrap();
        c.execute(
            "INSERT INTO items (id, uid, item_type, title, doi, source, created_at, updated_at)
             VALUES (1, 'U1', 'journalArticle', '旧论文', '10.5555/old.1', 'manual', 't', 't')",
            [],
        )
        .unwrap();
        assert_eq!(migrate(&mut c, MIGRATIONS, &backups).unwrap(), latest());
        assert!(backup::list(&backups).unwrap().iter().any(|b| b.label == "before-v39"));
        // 已有条目仍在，新表可用，不存在的条目受外键拦截
        assert!(
            c.execute(
                "INSERT INTO item_openalex (item_id, doi, openalex_id, refs, fetched_at) VALUES (999, '10.5555/x', 'W1', '[]', 't')",
                [],
            )
            .is_err()
        );
        c.execute(
            "INSERT INTO item_openalex (item_id, doi, openalex_id, refs, fetched_at) VALUES (1, '10.5555/old.1', 'W100', '[\"W200\"]', 't')",
            [],
        )
        .unwrap();
        let wid: Option<String> = c.query_row("SELECT openalex_id FROM item_openalex WHERE item_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(wid.as_deref(), Some("W100"));
        // 删条目时级联删除 OpenAlex 记录
        c.execute("DELETE FROM items WHERE id = 1", []).unwrap();
        let left: i64 = c.query_row("SELECT COUNT(*) FROM item_openalex", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
        // 备份里仍是 v38，没有 item_openalex
        let files: Vec<_> = std::fs::read_dir(&backups).unwrap().map(|e| e.unwrap().path()).collect();
        let snap = Connection::open(&files[0]).unwrap();
        assert_eq!(user_version(&snap).unwrap(), 38);
        assert!(!crate::transfer::table_names(&snap).unwrap().iter().any(|name| name == "item_openalex"));
    }

    /// 0040：新增 library_steps 表；已有文献保留，先做 before-v40 备份；备份里没有这张表
    #[test]
    fn v39_library_steps_upgrade() {
        let dir = temp_dir("v39-library-steps");
        let backups = dir.join("backups");
        let mut c = open(&dir.join("library.db")).unwrap();
        migrate(&mut c, &MIGRATIONS[..39], &backups).unwrap();
        c.execute("INSERT INTO items (id, uid, item_type, title, source, created_at, updated_at) VALUES (1, 'U1', 'book', '旧书', 'manual', 't', 't')", []).unwrap();
        assert_eq!(migrate(&mut c, MIGRATIONS, &backups).unwrap(), latest());
        assert!(backup::list(&backups).unwrap().iter().any(|b| b.label == "before-v40"));
        let title: String = c.query_row("SELECT title FROM items WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(title, "旧书");
        assert_eq!(c.query_row("SELECT COUNT(*) FROM library_steps", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        // 记一步、收走：表照常用
        let id = crate::edit::undo::stash(&c, "Claude · 改条目", "Claude", b"x", &[crate::search::DocRef::item(1)]).unwrap();
        assert_eq!(id, 1);
        let got = crate::edit::undo::unstash(&c).unwrap();
        assert_eq!((got.len(), got[0].label.as_str(), got[0].refs.as_slice()), (1, "Claude · 改条目", [crate::search::DocRef::item(1)].as_slice()));
        assert_eq!(c.query_row("SELECT COUNT(*) FROM library_steps", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        let files: Vec<_> = std::fs::read_dir(&backups).unwrap().map(|e| e.unwrap().path()).collect();
        let snap = Connection::open(&files[0]).unwrap();
        assert_eq!(user_version(&snap).unwrap(), 39);
        let has: i64 = snap.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'library_steps'", [], |r| r.get(0)).unwrap();
        assert_eq!(has, 0);
    }

    #[test]
    fn v40_local_reader_states_upgrade() {
        let dir = temp_dir("v40-reader-states");
        let backups = dir.join("backups");
        let mut c = open(&dir.join("library.db")).unwrap();
        migrate(&mut c, &MIGRATIONS[..40], &backups).unwrap();
        c.execute_batch("INSERT INTO files (sha256, size, ext, created_at) VALUES ('pdf', 100, 'pdf', 't');
            INSERT INTO attachments (id, uid, kind, sha256, created_at, updated_at) VALUES (1, 'A1', 'stored', 'pdf', 't', 't');").unwrap();
        let reading = serde_json::json!({"pageIndex": 2, "scale": "page-width"});
        crate::reader::reader_save_state(&c, 1, &reading).unwrap();
        assert_eq!(migrate(&mut c, MIGRATIONS, &backups).unwrap(), latest());
        assert!(backup::list(&backups).unwrap().iter().any(|b| b.label == "before-v41"));
        assert_eq!(crate::reader::reader_get(&c, 1).unwrap().state, Some(reading.clone()));
        let sha256 = "aa".repeat(32);
        assert!(crate::reader::local_state(&c, &sha256).unwrap().is_none());
        crate::reader::local_save_state(&c, &sha256, &reading).unwrap();
        assert_eq!(crate::reader::local_state(&c, &sha256).unwrap(), Some(reading));
    }

    /// 真实的升级路径：第 1 版库里已有数据 → 升到清库之前那一版，数据不丢、先做 before-v2 备份、新列为空。
    /// 再升过清库那一版的在 `transfer/tests.rs` 的 `old_libraries_are_reset_keeping_settings`
    #[test]
    fn version_1_with_data_upgrades_up_to_the_reset() {
        let dir = temp_dir("upgrade-real");
        let backups = dir.join("backups");
        let mut c = open(&dir.join("library.db")).unwrap();
        migrate(&mut c, &MIGRATIONS[..1], &backups).unwrap();
        c.execute(
            "INSERT INTO items (uid, item_type, title, source, created_at, updated_at) VALUES ('U1', 'book', '旧数据', 'manual', 't', 't')",
            [],
        )
        .unwrap();
        c.execute("INSERT INTO attachments (uid, item_id, kind, created_at, updated_at) VALUES ('A1', 1, 'linked_url', 't', 't')", []).unwrap();
        let before_reset = &MIGRATIONS[..RESET_VERSION as usize - 1];
        assert_eq!(migrate(&mut c, before_reset, &backups).unwrap(), RESET_VERSION - 1);
        let (title, meta): (String, Option<String>) = c.query_row("SELECT title, source_meta FROM items WHERE uid = 'U1'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((title.as_str(), meta), ("旧数据", None));
        let note_id: Option<i64> = c.query_row("SELECT note_id FROM attachments WHERE uid = 'A1'", [], |r| r.get(0)).unwrap();
        assert_eq!(note_id, None);
        let files: Vec<String> = std::fs::read_dir(&backups).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert!(files.len() == 1 && files[0].ends_with("-before-v2.db"), "{files:?}");
    }

    #[test]
    fn newer_database_is_refused() {
        let dir = temp_dir("newer");
        let mut c = open(&dir.join("library.db")).unwrap();
        c.pragma_update(None, "user_version", latest() + 1).unwrap();
        let e = migrate(&mut c, MIGRATIONS, &dir.join("backups")).unwrap_err();
        assert!(e.contains("比这个 App 支持的版本"), "{e}");
    }

    #[test]
    fn failed_migration_leaves_version_unchanged() {
        let dir = temp_dir("failed");
        let bad = [Migration { version: 1, name: "ok", sql: "CREATE TABLE a (x INTEGER) STRICT;" }, Migration { version: 2, name: "bad", sql: "CREATE TABLE a (y TEXT);" }];
        let mut c = open(&dir.join("library.db")).unwrap();
        assert!(migrate(&mut c, &bad, &dir.join("backups")).is_err());
        assert_eq!(user_version(&c).unwrap(), 1, "失败的那一步整体回滚");
    }
}
