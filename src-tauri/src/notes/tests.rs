use super::*;
use super::markdown::model_name;
use crate::db::tests::temp_dir;
use crate::local::Mode;

#[test]
fn studio_write_lock_serializes_independent_file_descriptors() {
    let dir = temp_dir("studio-flock");
    let studio = Studio::new(dir.join("Studio"));
    let first = WriteGuard::take(&studio).unwrap();
    let second = OpenOptions::new().write(true).open(studio.root.join(".pith/write.lock")).unwrap();
    let error = flock(&second, libc::LOCK_EX | libc::LOCK_NB).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    assert!(WriteGuard::try_take(&studio).unwrap().is_none());
    drop(first);
    flock(&second, libc::LOCK_EX | libc::LOCK_NB).unwrap();
    assert!(WriteGuard::try_take(&studio).unwrap().is_none());
    second.unlock().unwrap();
    assert!(WriteGuard::try_take(&studio).unwrap().is_some());
}

/// 起子进程的一瞬间描述符会多一份：主人放了手就得真放开，不等那一份关掉
#[test]
fn a_released_lock_is_free_even_while_a_child_holds_a_copy() {
    let dir = temp_dir("studio-flock-copy");
    let studio = Studio::new(dir.join("Studio"));
    let guard = WriteGuard::take(&studio).unwrap();
    let _copy = guard._file.0.try_clone().unwrap();
    assert!(WriteGuard::try_take(&studio).unwrap().is_none());
    drop(guard);
    assert!(WriteGuard::try_take(&studio).unwrap().is_some());
}

fn note(claim: &str, body: &str) -> String {
    format!("---\nclaim: {}\nconfidence: 中\n---\n{body}", json!(claim))
}

#[test]
fn required_headings_and_confidence() {
    let dir = temp_dir("notes-required");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |text: &str| store(&dir, &studio, Edit::Save(None), text, "pith", "", &local);
    for (body, missing) in [
        ("## 依据\n一条证据", "结论"),
        ("# Conclusion\nA finding", "依据"),
        ("## 结论\n```md\n# 依据\n```", "依据"),
        ("##结论\n## 依据", "结论"),
        // 该修 12：四格缩进的是代码，不算小标题
        ("## 结论\n    ## 依据", "依据"),
        ("## 结论\n~~~\n## 依据\n~~~", "依据"),
    ] {
        let err = save(&note("发现", body)).unwrap_err();
        assert!(matches!(err, EditError::Rejected(ref reason) if reason.contains(missing)), "{err:?}");
    }
    let body = "## 结论\n## 依据";
    assert!(matches!(save(&note("", body)), Err(EditError::Rejected(reason)) if reason.contains("claim")));
    let invalid = "---\nclaim: 发现\nconfidence: 较高\n---\n## 结论\n## 依据";
    assert!(matches!(save(invalid), Err(EditError::Rejected(reason)) if reason.contains("高、中或低")));
    assert!(log_list(&studio, 100).unwrap().is_empty());
    // 四格缩进的围栏不开围栏：后面的「依据」照认
    assert!(save(&note("缩进", "## 结论\n甲\n    ```\n## 依据\n乙")).is_ok());
}

#[test]
fn multilingual_length_boundaries() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-length");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    for (index, (count, body, warning, rejected)) in [
        (600, format!("# 结论\n## 依据\n{}", "字".repeat(596)), false, false),
        (601, format!("# 结论\n## 依据\n{} word", "字".repeat(596)), true, false),
        (1200, format!("# 结论\n## 依据\n{}", "字".repeat(1196)), true, false),
        (1201, format!("# 结论\n## 依据\n{}", "字".repeat(1197)), false, true),
        (400, format!("# Conclusion\n## Evidence\n{}", "word ".repeat(398)), false, false),
        (401, format!("# Conclusion\n## Evidence\n{}", "word ".repeat(399)), true, false),
        (800, format!("# Conclusion\n## Evidence\n{}", "word ".repeat(798)), true, false),
        (801, format!("# Conclusion\n## Evidence\n{}", "word ".repeat(799)), false, true),
        (400, format!("# Conclusion\n## Evidence\n{}", "слово ".repeat(398)), false, false),
        (401, format!("# Conclusion\n## Evidence\n{}", "한글2 ".repeat(399)), true, false),
        (800, format!("# Conclusion\n## Evidence\n{}", "слово ".repeat(798)), true, false),
        (801, format!("# Conclusion\n## Evidence\n{}", "한글 ".repeat(799)), false, true),
    ].into_iter().enumerate() {
        let result = store(&dir, &studio, Edit::Save(None), &note(&format!("长度 {index}"), &body), "pith", "", &local);
        if rejected {
            assert!(matches!(result, Err(EditError::Rejected(reason)) if reason.contains("超过硬上限 1")), "{count}");
        } else {
            let warnings = result.unwrap().warnings;
            assert_eq!(warnings.len(), usize::from(warning), "{count}");
            if warning {
                let limit = if body.starts_with("# 结论") { 600 } else { 400 };
                assert!(warnings[0].contains(&format!(" {} ", count - limit)));
            }
        }
    }
}

#[test]
fn section_keys_and_double_links() {
    for (zh, en, key) in [
        ("结论", "CONCLUSION", "conclusion"),
        ("依据", "Evidence", "evidence"),
        ("条件和例外", "Conditions and Exceptions", "conditions"),
        ("未解决", "Open Questions", "open"),
        ("相关", "Related", "related"),
    ] {
        assert_eq!(section_key(zh), Some(key));
        assert_eq!(section_key(en), Some(key));
    }
    assert_eq!(section_key("补充"), None);
    let text = "甲[[旧名|显示字]] 乙[[n-20261213-0012]] [[带[括号]的名]]";
    let links: Vec<_> = wiki_links(text).collect();
    assert_eq!(links.len(), 3);
    assert_eq!(links[0].target, LinkTarget::File("旧名"));
    assert_eq!(&text[links[0].target_range.clone()], "旧名");
    assert_eq!(links[0].label, Some("显示字"));
    assert_eq!(links[1].target, LinkTarget::Id("n-20261213-0012"));
    assert_eq!(links[2].target, LinkTarget::File("带[括号]的名"));
}

#[test]
fn program_fields_override_agent_yaml() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-fields");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    let text = r#"---
id: n-20011231-0007
claim: '调查："依据"'
answers:
  - "是什么"
as_of: 2024
confidence: 高
sources: [W99]
supersedes: n-20011231-0008
client: fake
model: claude-opus-5-5
created: old
updated: old
edits: 88
---
# conclusion
## Evidence ##
分组 [W3, C1；P5–7] 再引 [W3、P5，C2]
### 附录
"#;
    let saved = store(&dir, &studio, Edit::Save(None), text, "pith", &markdown::model_name("填错了"), &local).unwrap();
    assert!(saved.similar.is_empty());
    assert_eq!(saved.warnings.len(), 1);
    assert!(saved.warnings[0].contains("n-20011231-0008"));
    assert_ne!(saved.id, "n-20011231-0007");
    let rendered = fs::read_to_string(studio.abs(&saved.path).unwrap()).unwrap();
    let (head, _) = split_head(&rendered).unwrap();
    let fields = yaml(head).unwrap();
    assert_eq!(fields["id"].as_str(), Some(saved.id.as_str()));
    assert_eq!(fields["claim"].as_str(), Some("调查：\"依据\""));
    assert_eq!(fields["client"].as_str(), Some("pith"));
    assert_eq!(fields["model"].as_str(), Some("填错了"));
    assert_eq!(fields["edits"].as_i64(), Some(1));
    let created = fields["created"].as_str().unwrap();
    assert_eq!(created, fields["updated"].as_str().unwrap());
    assert_eq!(created.len(), 22);
    assert_eq!(created[..10].replace('-', ""), id_parts(&saved.id).unwrap().0);
    assert_eq!(head.lines().map(|line| line.split_once(':').unwrap().0).collect::<Vec<_>>(),
        ["id", "claim", "answers", "as_of", "confidence", "sources", "supersedes", "client", "model", "created", "updated", "edits"]);
    assert!(head.contains("answers: [\"是什么\"]"));
    assert!(head.contains("as_of: \"2024\""));
    assert!(head.contains("sources: [\"W3\",\"P5\",\"P6\",\"P7\"]"));
    assert_eq!(model_name(" Claude-Opus-5-5-20261211@default "), "claude-opus-5-5");
    assert_eq!(model_name("gemini-4-neon"), "gemini-4-neon");
    assert_eq!(model_name("GPT-6.3-ASTRA"), "gpt-6.3-astra");
    // 没见过的编号照样记下来，不当成没填
    assert_eq!(model_name("gpt-6"), "gpt-6");
    assert_eq!(model_name("claude-opus-9-20301231"), "claude-opus-9");
    assert_eq!(model_name("DeepSeek\n V4.1 Flash"), "DeepSeek V4.1 Flash");
    assert_eq!(model_name("@default"), "unknown");
    assert_eq!(model_name(" "), "unknown");
}

#[test]
fn ids_and_claim_file_names() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-names");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    let body = "## 结论\n## 依据";
    let claim = " .甲/\\:*?\"<>|\u{0001}   乙. ";
    let save = |claim, body: &str| store(&dir, &studio, Edit::Save(None), &note(claim, body), "pith", "", &local).unwrap();
    let first = save(claim, body);
    let second = save(claim, &format!("{body}\n二"));
    let third = save(claim, &format!("{body}\n三"));
    assert_eq!(first.path, "Notes/甲 乙.md");
    assert_eq!(second.path, "Notes/甲 乙 (2).md");
    assert_eq!(third.path, "Notes/甲 乙 (3).md");
    let (day, n) = id_parts(&first.id).unwrap();
    assert_eq!(n, 1);
    assert_eq!(id_parts(&second.id), Some((day, 2)));
    assert_eq!(id_parts(&third.id), Some((day, 3)));
    let name = note_path(&studio.notes(), &"字".repeat(105), None).unwrap();
    let stem = name.file_stem().unwrap().to_str().unwrap();
    assert!(stem.chars().count() <= 100 && stem.len() > 200);
    let saved = save(&"a".repeat(105), body);
    assert_eq!(saved.path, format!("Notes/{}.md", "a".repeat(100)));
    let text = fs::read_to_string(studio.abs(&saved.path).unwrap()).unwrap();
    assert!(!text.contains("answers:") && !text.contains("as_of:") && !text.contains("supersedes:"));
}

#[test]
fn rename_updates_links_and_undo_restores_all_files() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-undo");
    let studio = Studio::new(dir.join("Studio"));
    let data = dir.join("data");
    let local = LocalModels::new(Mode::Off, studio.llm());
    let saved = store(&data, &studio, Edit::Save(None), "---\nclaim: 旧名\nconfidence: 高\n---\n## 结论\n## 依据\n原文 [P5]", "pith", "claude-opus-4-1", &local).unwrap();
    let before = fs::read_to_string(studio.abs(&saved.path).unwrap()).unwrap();
    let related = studio.notes().join("别篇.md");
    let link_body = format!("## 相关\n[[旧名]] [[旧名|显示字]] [[{}]] [[旧名补充]]\n", saved.id);
    fs::write(&related, &link_body).unwrap();
    let edit = Edit::Save(Some(&saved.id));
    let rejected = store(&data, &studio, edit, &note("新名", "## Evidence"), "pith", "", &local);
    assert!(matches!(rejected, Err(EditError::Rejected(reason)) if reason.contains("结论")));

    let updated = store(&data, &studio, edit, "---\nclaim: 新名\nconfidence: 中\n---\n# Conclusion\n# Evidence\n新区间 [P6]", "codex", "gpt-6.2-sol", &local).unwrap();
    assert_eq!(updated.id, saved.id);
    assert_eq!(updated.path, "Notes/新名.md");
    assert!(!studio.abs(&saved.path).unwrap().exists());
    let after = fs::read_to_string(studio.abs(&updated.path).unwrap()).unwrap();
    let fields = yaml(split_head(&after).unwrap().0).unwrap();
    let old = yaml(split_head(&before).unwrap().0).unwrap();
    assert_eq!(fields["created"], old["created"]);
    assert_eq!(fields["edits"].as_i64(), Some(2));
    assert_eq!(fields["sources"][0].as_str(), Some("P6"));
    let linked = format!("## 相关\n[[新名]] [[新名|显示字]] [[{}]] [[旧名补充]]\n", saved.id);
    assert_eq!(fs::read_to_string(&related).unwrap(), linked);

    let rows = log_list(&studio, 100).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].entry.action, "update");
    assert_eq!(rows[0].entry.client, "codex");
    assert_eq!(rows[0].entry.model, "gpt-6.2-sol");
    assert_eq!(rows[0].entry.round.as_ref().unwrap().files.len(), 3);
    let entry = rows[0].entry.id.clone();
    fs::write(&related, "又改过").unwrap();
    assert_eq!(log_undo(&data, &studio, &entry).unwrap_err(), "后来又改过：别篇.md");
    assert_eq!(log_list(&studio, 100).unwrap().len(), 2);
    assert_eq!(fs::read_to_string(studio.abs(&updated.path).unwrap()).unwrap(), after);
    fs::write(&related, &linked).unwrap();
    log_undo(&data, &studio, &entry).unwrap();

    assert_eq!(fs::read_to_string(studio.abs(&saved.path).unwrap()).unwrap(), before);
    assert!(!studio.abs(&updated.path).unwrap().exists());
    assert_eq!(fs::read_to_string(&related).unwrap(), link_body);
    let rows = log_list(&studio, 100).unwrap();
    assert_eq!(rows.iter().map(|row| row.entry.action.as_str()).collect::<Vec<_>>(), ["undo", "update", "save"]);
    assert_eq!(rows[0].entry.undoes.as_deref(), Some(entry.as_str()));
    assert_eq!(rows[0].entry.note.as_deref(), Some(saved.id.as_str()));
    assert_eq!(rows[0].entry.title, "新名");
    assert_eq!(rows[2].entry.path, saved.path);
    assert_eq!(rows.iter().map(|row| (row.undone, row.can_undo)).collect::<Vec<_>>(), [(false, false), (true, false), (false, true)]);
    assert_eq!(fs::read_to_string(studio.root.join(".pith/log.jsonl")).unwrap().lines().count(), 3);
    assert!(!log_undo(&data, &studio, &entry).unwrap());
}

#[test]
fn ids_advance_after_undo_and_deletion() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-id-counter");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let day = local_minute(&crate::text::now_iso()).unwrap()[..10].replace('-', "");
    fs::write(studio.notes().join("旧笔记.md"), format!("---\nid: n-{day}-0007\n---\n")).unwrap();
    let save = |claim| store(&dir, &studio, Edit::Save(None), &note(claim, "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let first = save("要撤回的笔记");
    assert_eq!(id_parts(&first.id), Some((day.as_str(), 8)));
    let entry = log_list(&studio, 1).unwrap().pop().unwrap().entry;
    log_undo(&dir, &studio, &entry.id).unwrap();
    let second = save("要手工删除的笔记");
    assert_eq!(id_parts(&second.id), Some((day.as_str(), 9)));
    fs::remove_file(studio.abs(&second.path).unwrap()).unwrap();
    assert_eq!(id_parts(&save("新笔记").id), Some((day.as_str(), 10)));
    let _guard = WriteGuard::take(&studio).unwrap();
    assert_eq!(next_serial(&studio, "c", &day, 1).unwrap(), 2);
    assert_eq!(next_serial(&studio, "n", "20000101", 0).unwrap(), 1);
    assert_eq!(next_serial(&studio, "n", &day, 0).unwrap(), 11);
}

#[test]
fn broken_log_line_keeps_other_entries_readable_and_undoable() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-broken-log");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |claim| store(&dir, &studio, Edit::Save(None), &note(claim, "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let first = save("第一篇");
    log::open(&studio).unwrap().write_all(b"{broken\n\xff\n").unwrap();
    let second = save("第二篇");
    let rows = log_list(&studio, 10).unwrap();
    assert_eq!(rows.iter().map(|row| row.entry.path.as_str()).collect::<Vec<_>>(), [second.path, first.path]);
    log_undo(&dir, &studio, &rows[1].entry.id).unwrap();
    assert!(!studio.abs(&rows[1].entry.path).unwrap().exists());
}

#[test]
fn new_and_renamed_notes_preserve_an_occupied_target() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-occupied-target");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let target = note_path(&studio.notes(), "新名", None).unwrap();
    let old = studio.notes().join("旧名.md");
    fs::write(&old, "旧笔记").unwrap();
    fs::write(&target, "外面刚放进来的笔记").unwrap();
    {
        let _guard = WriteGuard::take(&studio).unwrap();
        for old in [None, Some(old.clone())] {
            let entry = LogEntry {
                id: crate::common::new_uid().unwrap(), at: crate::text::now_iso(),
                action: "save".into(), kind: "note".into(), path: studio.rel(&target).unwrap(),
                note: None, title: "新名".into(), client: "pith".into(), model: String::new(),
                deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: BTreeMap::new(),
            };
            let writes = [Write { expected: None, old, target: target.clone(), text: Some("要写的新内容".into()) }];
            assert!(String::from(commit_files(&dir, &studio, &studio.notes(), &writes, entry, true, &crate::notes::NEVER).unwrap_err()).contains("已存在"));
        }
    }
    assert_eq!(fs::read_to_string(&target).unwrap(), "外面刚放进来的笔记");
    assert_eq!(fs::read_to_string(&old).unwrap(), "旧笔记");
    assert!(log_list(&studio, 10).unwrap().is_empty());
}

fn superseding(claim: &str, old: &str) -> String {
    format!("---\nclaim: {}\nconfidence: 中\nsupersedes: {old}\n---\n## 结论\n## 依据", json!(claim))
}

/// 取代不能绕成环：两篇互相取代、三篇绕一圈都拦下；不成环的照写
#[test]
fn supersedes_cycles_are_rejected() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-supersede-cycle");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |edit, text: &str| store(&dir, &studio, edit, text, "pith", "", &local);
    let a = save(Edit::Save(None), &note("甲", "## 结论\n## 依据")).unwrap().id;
    let b = save(Edit::Save(None), &superseding("乙", &a)).unwrap().id;
    let cycle = |r: Result<Saved, EditError>| matches!(r, Err(EditError::Rejected(ref why)) if why.contains("互相取代"));
    assert!(cycle(save(Edit::Save(Some(&a)), &superseding("甲", &b))), "两篇互相取代");
    assert!(cycle(save(Edit::Save(Some(&a)), &superseding("甲", &a))), "取代自己");
    let c = save(Edit::Save(None), &superseding("丙", &b)).unwrap().id;
    assert!(cycle(save(Edit::Save(Some(&a)), &superseding("甲", &c))), "三篇绕一圈");
    assert!(matches!(supersede(&dir, &studio, &a, &c, Seen::Unasked, "pith", None, &NEVER), Err(EditError::Rejected(ref why)) if why.contains("互相取代")));
    // 丙原来取代乙，再取代甲，不算环
    supersede(&dir, &studio, &c, &a, Seen::Unasked, "pith", None, &NEVER).unwrap();
    // 合并：乙并进甲；丙取代甲，甲再取代丙就成环
    assert!(cycle(save(Edit::Merge { keep: &a, drop: &b }, &superseding("甲", &c))));
    save(Edit::Merge { keep: &a, drop: &b }, &note("甲", "## 结论\n## 依据")).unwrap();
    assert_eq!(log_list(&studio, 100).unwrap().iter().filter(|r| r.entry.action == "merge").count(), 1);
}

/// 外面放进来、没有编号的笔记也算相似笔记（交回路径），能按这个路径并掉
#[test]
fn notes_without_ids_are_similar_by_path_and_can_be_merged() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-idless-similar");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let outside = studio.notes().join("外面放的.md");
    fs::write(&outside, "# 人口普查的抽样误差估计\n按地区分层").unwrap();
    let c = studio_index::open(&dir).unwrap();
    studio_index::sync(&c, &studio, &studio_index::TREES.map(str::to_string), false, true).unwrap();
    let claim = "人口普查的抽样误差估计";
    let saved = store(&dir, &studio, Edit::Save(None), &note(claim, "## 结论\n## 依据"), "pith", "", &local).unwrap();
    assert_eq!(saved.similar, ["Notes/外面放的.md"]);
    let merged = store(&dir, &studio, Edit::Merge { keep: &saved.id, drop: "Notes/外面放的.md" }, &note(claim, "## 结论\n按地区分层\n## 依据"), "pith", "", &local).unwrap();
    assert_eq!(merged.id, saved.id);
    assert!(!outside.exists());
    assert!(matches!(store(&dir, &studio, Edit::Merge { keep: &saved.id, drop: "Notes/不在.md" }, &note(claim, "## 结论\n## 依据"), "pith", "", &local), Err(EditError::Missing)));
}

/// 撤回时笔记所在的子文件夹换成了软链接：不撤，链接那头的文件不动
#[test]
fn undo_refuses_a_subfolder_replaced_by_a_symlink() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-undo-symlink");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    let saved = store(&dir, &studio, Edit::Save(None), &note("甲", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let sub = studio.notes().join("分类");
    fs::create_dir(&sub).unwrap();
    fs::rename(studio.abs(&saved.path).unwrap(), sub.join("甲.md")).unwrap();
    let updated = store(&dir, &studio, Edit::Save(Some(&saved.id)), &note("甲", "## 结论\n改过\n## 依据"), "pith", "", &local).unwrap();
    assert_eq!(updated.path, "Notes/分类/甲.md");
    let elsewhere = dir.join("别处");
    fs::rename(&sub, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &sub).unwrap();
    let after = fs::read_to_string(elsewhere.join("甲.md")).unwrap();
    let err = log_undo(&dir, &studio, updated.log_id.as_deref().unwrap()).unwrap_err();
    assert!(err.contains("软链接"), "{err}");
    assert_eq!(fs::read_to_string(elsewhere.join("甲.md")).unwrap(), after);
}

/// 写到一半崩了留下的暂存：放了超过一天、名字对得上的下次写时清掉；新的、名字不像的不动
#[test]
fn stale_write_stages_are_cleared_on_the_next_write() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-stale-stages");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let pith = studio.root.join(".pith");
    fs::create_dir_all(&pith).unwrap();
    let uid = || crate::common::new_uid().unwrap();
    let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 24 * 3600);
    let age = |p: &Path| File::open(p).unwrap().set_modified(old_time).unwrap();
    let stale = pith.join(format!(".write-{}", uid()));
    fs::create_dir(&stale).unwrap();
    // 崩在换之前：原文件没动，旁边那份只写了半截
    fs::write(studio.notes().join("旧.md"), "原文").unwrap();
    fs::write(stale.join("origins.json"), br#"["Notes/\u65e7.md"]"#).unwrap();
    fs::write(stale.join("old-0"), "原文").unwrap();
    fs::write(stale.join("new-0"), "半截").unwrap();
    let fresh = pith.join(format!(".write-{}", uid()));
    fs::create_dir(&fresh).unwrap();
    let lookalike = pith.join(".write-backup");
    fs::create_dir(&lookalike).unwrap();
    age(&lookalike);
    let tmp = studio.notes().join(format!("{}-0.pith-write.tmp", stale.file_name().unwrap().to_str().unwrap()));
    fs::write(&tmp, "半").unwrap();
    age(&tmp);
    age(&stale);
    let fresh_tmp = studio.notes().join(format!(".write-{}-1.pith-write.tmp", uid()));
    fs::write(&fresh_tmp, "正在写").unwrap();
    store(&dir, &studio, Edit::Save(None), &note("甲", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    assert!(!stale.exists() && !tmp.exists());
    assert_eq!(fs::read_to_string(studio.notes().join("旧.md")).unwrap(), "原文");
    assert!(fresh.is_dir() && lookalike.is_dir() && fresh_tmp.is_file());
}

#[test]
fn stale_writes_restore_known_originals_and_keep_the_rest() {
    let dir = temp_dir("notes-recover-stages");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let pith = studio.root.join(".pith");
    let stale = pith.join(format!(".write-{}", crate::common::new_uid().unwrap()));
    let legacy = pith.join(format!(".write-{}", crate::common::new_uid().unwrap()));
    fs::create_dir_all(&stale).unwrap();
    fs::create_dir(&legacy).unwrap();
    fs::write(legacy.join("old-0"), "找不到原位").unwrap();
    fs::write(stale.join("old-0"), "甲原件").unwrap();
    fs::write(stale.join("old-1"), "乙原件").unwrap();
    fs::write(stale.join("origins.json"), br#"["Notes/a.md","Notes/b.md"]"#).unwrap();
    fs::write(studio.notes().join("b.md"), "站主保存").unwrap();
    let age = std::time::SystemTime::now() - STALE_WRITE * 2;
    for stage in [&stale, &legacy] {
        File::open(stage).unwrap().set_modified(age).unwrap();
    }
    clear_stale_writes(&studio);
    assert_eq!(fs::read_to_string(studio.notes().join("a.md")).unwrap(), "甲原件");
    assert!(!stale.join("old-0").exists());
    assert_eq!(fs::read_to_string(studio.notes().join("b.md")).unwrap(), "站主保存");
    assert_eq!(fs::read_to_string(stale.join("old-1")).unwrap(), "乙原件");
    assert_eq!(fs::read_to_string(legacy.join("old-0")).unwrap(), "找不到原位");
}

/// 换到一半崩了，旁边那份是要换上去的、换下来的原文才清；是外面那一刻刚存的就另存，不清掉
#[test]
fn a_leftover_swap_keeps_what_an_editor_saved() {
    let dir = temp_dir("notes-recover-swap");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let old_time = std::time::SystemTime::now() - STALE_WRITE * 2;
    let left = |name: &str, beside: &str| {
        let id = crate::common::new_uid().unwrap();
        let stage = studio.root.join(".pith").join(format!(".write-{id}"));
        fs::create_dir_all(&stage).unwrap();
        fs::write(studio.notes().join(name), "新稿").unwrap();
        fs::write(stage.join("origins.json"), json!([format!("Notes/{name}")]).to_string()).unwrap();
        fs::write(stage.join("old-0"), "原文").unwrap();
        fs::write(stage.join("new-0"), "新稿").unwrap();
        let tmp = studio.notes().join(format!(".write-{id}-0.pith-write.tmp"));
        fs::write(&tmp, beside).unwrap();
        File::open(&stage).unwrap().set_modified(old_time).unwrap();
        tmp
    };
    // 已经换上去了，旁边的「新」不会是写了半截的新稿
    let all = [left("a.md", "原文"), left("b.md", "新"), left("c.md", "站主刚存的")];
    clear_stale_writes(&studio);
    assert!(all.iter().all(|tmp| !tmp.exists()));
    let mut beside: Vec<_> = fs::read_dir(studio.notes()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".rollback-"))
        .map(|e| (e.file_name().to_string_lossy()[..4].to_string(), fs::read_to_string(e.path()).unwrap())).collect();
    beside.sort();
    assert_eq!(beside, [("b.md".to_string(), "新".to_string()), ("c.md".into(), "站主刚存的".into())]);
    assert_eq!(fs::read_to_string(studio.notes().join("c.md")).unwrap(), "新稿");
}

/// 日志太大了换一份新的，旧的留一份，列表和撤回照样看得到旧的
#[test]
fn big_logs_rotate_and_keep_one_old_file() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-log-rotate");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |claim: &str| store(&dir, &studio, Edit::Save(None), &note(claim, "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let first = save("甲");
    let log = studio.root.join(".pith/log.jsonl");
    let old = studio.root.join(".pith/log.1.jsonl");
    let pad = format!("{}\n", json!({ "pad": "x".repeat(5 * 1024 * 1024) }));
    std::io::Write::write_all(&mut OpenOptions::new().append(true).open(&log).unwrap(), pad.as_bytes()).unwrap();
    let second = save("乙");
    assert!(old.is_file());
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 1);
    save("丙");
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 2);
    let rows = log_list(&studio, 10).unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().any(|r| Some(&r.entry.id) == first.log_id.as_ref()) && rows.iter().any(|r| Some(&r.entry.id) == second.log_id.as_ref()));
    assert!(log_undo(&dir, &studio, first.log_id.as_deref().unwrap()).unwrap());
    assert!(!studio.abs(&first.path).unwrap().exists());
}

/// 日志轮转掉几轮，挪过位置的那几行还在：旧名一直认得出；停在半路再来一次不丢不重
#[test]
fn old_names_outlive_the_rotating_log() {
    let dir = temp_dir("notes-log-moved");
    let studio = Studio::new(dir.join("Studio"));
    let _guard = WriteGuard::take(&studio).unwrap();
    let pith = studio.root.join(".pith");
    fs::create_dir_all(&pith).unwrap();
    let line = |id: &str, action: &str, hashes: serde_json::Value| format!("{}\n", json!({
        "id": id, "at": "2026-12-23T10:00:00+08:00", "action": action, "kind": "map", "path": "Maps/新/content.json", "title": "新", "client": "pith", "model": "",
        "round": { "project": "studio", "folders": [], "files": [] }, "hashes": hashes,
    }));
    let pad = |name: &str| std::io::Write::write_all(&mut OpenOptions::new().create(true).append(true).open(pith.join(name)).unwrap(), format!("{}\n", json!({ "pad": "x".repeat(5 * 1024 * 1024) })).as_bytes()).unwrap();
    fs::write(pith.join("log.1.jsonl"), line("save", "edit", json!({ "Maps/新/content.json": 1 })) + &line("move", "rename", json!({ "Maps/旧/content.json": null, "Maps/新/content.json": 1 }))).unwrap();
    // 上一次收下了、还没盖掉就停了，末行只写了一半
    fs::write(pith.join("moved.jsonl"), "{\"id\":\"mo").unwrap();
    pad("log.jsonl");
    let ids = || log::entries(&studio).unwrap().into_iter().map(|e| (e.id, e.round.is_some())).collect::<Vec<_>>();
    assert_eq!(ids(), [("save".into(), true), ("move".into(), true)]);
    for _ in 0..3 {
        log::open(&studio).unwrap();
        assert_eq!(ids(), [("move".into(), false)]);
        // 两边都有的时候留带快照的那份
        let old = fs::read(pith.join("log.1.jsonl")).unwrap();
        fs::write(pith.join("log.1.jsonl"), line("move", "rename", json!({ "Maps/旧/content.json": null, "Maps/新/content.json": 1 }))).unwrap();
        assert_eq!(ids(), [("move".into(), true)]);
        fs::write(pith.join("log.1.jsonl"), old).unwrap();
        pad("log.jsonl");
    }
    let kept = fs::read_to_string(pith.join("moved.jsonl")).unwrap();
    assert_eq!(kept.matches("\"move\"").count(), 1, "{kept}");
    let names = log::aliases(&log::entries(&studio).unwrap(), |now| match now { log::Now::Folder(f) => Some(f.to_string()), log::Now::Id(_) => None });
    assert_eq!(names["Maps/旧"], "Maps/新");
}

/// 轮转以后：合并照记下的编号认，撤了的不认；让出去的名字记得给过谁；只剩归档的当过期，撤过的还算撤过
#[test]
fn what_the_archive_keeps() {
    let dir = temp_dir("notes-log-archive");
    let studio = Studio::new(dir.join("Studio"));
    let _guard = WriteGuard::take(&studio).unwrap();
    let pith = studio.root.join(".pith");
    fs::create_dir_all(&pith).unwrap();
    let line = |id: &str, action: &str, note: &str, more: serde_json::Value| {
        let mut row = json!({ "id": id, "at": "2026-12-23T10:00:00+08:00", "action": action, "kind": "note", "note": note, "title": "", "client": "pith", "model": "" });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        format!("{row}\n")
    };
    let merge = |id: &str, drop: &str| line(id, "merge", "a", json!({ "path": "Notes/甲.md", "merged": drop, "hashes": { "Notes/甲.md": 1, format!("Notes/{drop}.md"): null } }));
    fs::write(pith.join("log.1.jsonl"), [
        line("move", "update", "a", json!({ "path": "Notes/甲.md", "hashes": { "Notes/旧.md": null, "Notes/甲.md": 1 } })),
        line("early", "save", "x", json!({ "path": "Notes/旧.md", "hashes": { "Notes/旧.md": 2 } })),
        line("reuse", "update", "x", json!({ "path": "Notes/旧.md", "hashes": { "Notes/旧.md": 3 } })),
        line("other", "update", "y", json!({ "path": "Notes/别的.md", "hashes": { "Notes/别的.md": 3 } })),
        merge("m1", "b"),
        merge("m2", "c"),
        line("u2", "undo", "a", json!({ "path": "Notes/甲.md", "undoes": "m2", "hashes": { "Notes/甲.md": 1, "Notes/c.md": 1 } })),
    ].concat()).unwrap();
    assert!(log::undone(&studio).unwrap().contains("m2"));
    fs::write(pith.join("log.jsonl"), format!("{}\n", json!({ "pad": "x".repeat(5 * 1024 * 1024) }))).unwrap();
    log::open(&studio).unwrap();
    let entries = log::entries(&studio).unwrap();
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["move", "reuse", "m1", "m2", "u2"]);
    let names = log::aliases(&entries, |now| match now { log::Now::Id("a") => Some("甲"), _ => None });
    assert_eq!((names.get("b"), names.get("Notes/b"), names.get("c"), names.get("Notes/c"), names.get("Notes/旧")), (Some(&"甲"), Some(&"甲"), None, None, None));
    assert!(log::undone(&studio).unwrap().contains("m2"), "对话里那一行照旧是撤过的");
    // 早先的合并没记被并的编号，两行分在两份日志里：轮转之前补上，坏行不动
    let pad = format!("{}\n", json!({ "pad": "x".repeat(5 * 1024 * 1024) }));
    fs::write(pith.join("log.1.jsonl"), line("saved", "save", "d", json!({ "path": "Notes/丁.md", "hashes": { "Notes/丁.md": 1 } }))).unwrap();
    fs::write(pith.join("log.jsonl"), line("m3", "merge", "a", json!({ "path": "Notes/甲.md", "hashes": { "Notes/甲.md": 1, "Notes/丁.md": null } })) + &pad).unwrap();
    log::open(&studio).unwrap();
    assert!(fs::read_to_string(pith.join("log.1.jsonl")).unwrap().ends_with(&pad));
    let entries = log::entries(&studio).unwrap();
    assert!(entries.iter().all(|e| e.id != "saved"));
    let names = log::aliases(&entries, |now| match now { log::Now::Id("a") => Some("甲"), _ => None });
    assert_eq!(names.get("d"), Some(&"甲"));
    drop(_guard);
    assert_eq!(log_undo(&dir, &studio, "m1").unwrap_err(), log::MISSING_LOG);
}

/// Studio 日志被硬链接到别的文件（Decks 成品、记录）：不往同一份里追加
#[test]
fn hard_linked_log_is_refused() {
    let dir = temp_dir("notes-log-hardlink");
    let studio = Studio::new(dir.join("Studio"));
    fs::create_dir_all(studio.root.join(".pith")).unwrap();
    let victim = dir.join("A-v1.pptx");
    fs::write(&victim, b"deck").unwrap();
    fs::hard_link(&victim, studio.root.join(".pith/log.jsonl")).unwrap();
    let err = log::open(&studio).unwrap_err();
    assert!(err.contains("单独的实际文件"), "{err}");
    assert_eq!(fs::read(&victim).unwrap(), b"deck");
    fs::remove_file(studio.root.join(".pith/log.jsonl")).unwrap();
    log::open(&studio).unwrap().write_all(b"{}\n").unwrap();
}

/// 核对和替换之间没有空当：换下来的不是预期那份就换回去
#[test]
fn a_file_changed_at_the_last_moment_is_put_back() {
    let dir = temp_dir("notes-put-over");
    let (new, target) = (dir.join("new"), dir.join("target"));
    for (there, ok) in [("旧的", true), ("别人刚存的", false)] {
        fs::write(&new, "新的").unwrap();
        fs::write(&target, there).unwrap();
        assert_eq!(super::put_over(&new, &target, "旧的").unwrap(), if ok { Put::Done } else { Put::Changed(None) });
        assert_eq!(fs::read_to_string(&target).unwrap(), if ok { "新的" } else { there });
        assert_eq!(fs::read_to_string(&new).ok().as_deref(), ok.then_some(there));
    }
    // 放回去之前外面又存了一次：后一回在原处，前一回另存，交回在哪
    fs::write(&new, "新的").unwrap();
    fs::write(&target, "前一回").unwrap();
    let at = target.clone();
    super::MIDWAY.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::write(at, "后一回").unwrap())));
    let Put::Changed(Some(other)) = super::put_over(&new, &target, "旧的").unwrap() else { panic!() };
    assert_eq!((fs::read_to_string(&target).unwrap().as_str(), fs::read_to_string(other).unwrap().as_str()), ("后一回", "前一回"));
}

/// 回话丢了客户端再存一次：认回那一篇，不多一篇、不多记一次修改
#[test]
fn saving_the_same_note_again_finds_the_first_one() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-again");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let text = "---\nclaim: 覆盖不足会引入偏差\nconfidence: 高\nas_of: 2026\n---\n## 结论\n见试访\n## 依据\n试访记录";
    let save = |id, text: &str| store(&dir, &studio, Edit::Save(id), text, "codex-mcp-client", "gpt-6.3-astra", &local).unwrap();
    let first = save(None, text);
    let bytes = fs::read(studio.abs(&first.path).unwrap()).unwrap();
    for id in [None, Some(first.id.as_str())] {
        let again = save(id, &format!("{text}\n"));
        assert_eq!((again.id.as_str(), again.path.as_str(), again.log_id), (first.id.as_str(), first.path.as_str(), None));
    }
    assert_eq!(fs::read(studio.abs(&first.path).unwrap()).unwrap(), bytes);
    assert_eq!(log_list(&studio, 100).unwrap().len(), 1);
    // 警告照样给；取代关系标第二次不算修改
    let other = save(None, &note("另一篇", "## 结论\n## 依据"));
    let lost = text.replace("as_of: 2026", "supersedes: n-20200101-0001");
    for _ in 0..2 {
        assert_eq!(save(None, &lost).warnings.len(), 1);
    }
    let mark = || super::supersede(&dir, &studio, &other.id, &first.id, Seen::Unasked, "pith", None, &NEVER).unwrap().1;
    assert!(mark().is_some() && mark().is_none());
    // 头部长到扫不全的也认得回；编号不合规的不认
    let long = format!("---\nclaim: 长头部\nconfidence: 高\nanswers: {}\n---\n## 结论\n## 依据", json!(vec!["问".repeat(100); 40]));
    assert_eq!(save(None, &long).id, save(None, &long).id);
    fs::write(studio.notes().join("外面放的.md"), "---\nid: 随手写的\nclaim: 外面的\nconfidence: 高\n---\n## 结论\n## 依据").unwrap();
    assert!(id_parts(&save(None, "---\nclaim: 外面的\nconfidence: 高\n---\n## 结论\n## 依据").id).is_some());
    // 缩进变了就是改了
    let code = save(None, &note("代码", "    算一下\n## 结论\n## 依据"));
    assert!(save(Some(&code.id), &note("代码", "算一下\n## 结论\n## 依据")).log_id.is_some());
    // 差一处就是另一篇
    assert_ne!(save(None, &text.replace("高", "中")).id, first.id);
    assert_ne!(save(None, &text.replace("试访记录", "普查")).id, first.id);
}

/// 改稿带着读到的版本：没带、中间别人改过就退回，别人写的还在；已经是这份的认回。程序自己改的不核
#[test]
fn an_old_rev_never_overwrites_a_later_change() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-rev");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let text = |body: &str| note("抽样", &format!("## 结论\n{body}\n## 依据"));
    let first = store(&dir, &studio, Edit::Save(None), &text("原稿"), "claude-ai", "", &local).unwrap();
    let disk = || fs::read_to_string(studio.abs(&first.path).unwrap()).unwrap();
    let save = |body: &str, seen: Option<&str>| store_seen(&dir, &studio, Edit::Save(Some(&first.id)), &text(body), Seen::Tool { rev: seen, drop: None }, "claude-ai", "opus", &local, &NEVER);
    let read = form::rev(&disk());
    assert!(save("甲改的", Some(&read)).unwrap().log_id.is_some());
    // 没收到回话，照原样再交：认回，不算冲突
    assert_eq!(save("甲改的", Some(&read)).unwrap().log_id, None);
    let second = save("乙改的", Some(&form::rev(&disk()))).unwrap();
    let theirs = disk();
    // 存完给的就是盘上这一版，能接着用
    assert_eq!(second.rev, Some(form::rev(&theirs)));
    let refused = |seen: Option<&str>| {
        let Err(EditError::Conflict(conflict)) = save("丙改的", seen) else { panic!("该退回") };
        assert_eq!(disk(), theirs);
        conflict
    };
    let stale = refused(Some(&read));
    assert_eq!((stale.target.as_str(), stale.path.as_deref(), stale.rev.as_str(), stale.by.as_str()), (first.id.as_str(), Some(first.path.as_str()), form::rev(&theirs).as_str(), "claude-ai · opus"));
    assert_eq!(stale.at[..10], crate::text::local_day(&crate::text::now_iso()));
    assert_eq!(stale.changes.as_deref().unwrap(), ["-原稿", "+乙改的"]);
    let none = refused(None);
    assert!(none.changes.is_none() && none.message().contains("要带 rev") && none.message().contains(&stale.rev), "{}", none.message());
    assert_eq!(save("乙改的", None).unwrap().rev, Some(stale.rev));
    // 编出来的版本：照实说找不到
    for made in ["0", "不是版本"] {
        let unknown = refused(Some(made));
        assert!(unknown.changes.is_none() && unknown.message().contains("找不到你读的那版"));
    }
    // 在 Pith 外面改的认得出；改过名的，旧名下的那一版也找得到
    let renamed = store(&dir, &studio, Edit::Save(Some(&first.id)), &note("抽样改名", "## 结论\n乙改的\n## 依据"), "pith", "", &local).unwrap();
    let at = studio.abs(&renamed.path).unwrap();
    fs::write(&at, fs::read_to_string(&at).unwrap().replace("乙改的", "站主手改")).unwrap();
    let Err(EditError::Conflict(outside)) = save("丙改的", Some(&read)) else { panic!("该退回") };
    assert!(outside.by.contains("Pith 以外"), "{}", outside.by);
    assert_eq!(outside.changes.unwrap(), ["-claim: \"抽样\"", "+claim: \"抽样改名\"", "-原稿", "+站主手改"]);
}

/// 合并两篇都要核；并好了又来一次认回，并好以后又改过的说清楚，撤回了的不算并过
#[test]
fn merging_checks_both_notes_and_finds_a_finished_merge() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-merge-rev");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let text = |claim: &str, body: &str| note(claim, &format!("## 结论\n{body}\n## 依据"));
    let save = |claim: &str| store(&dir, &studio, Edit::Save(None), &text(claim, "原稿"), "claude-ai", "", &local).unwrap();
    let (keep, drop) = (save("甲"), save("乙"));
    let linked = store(&dir, &studio, Edit::Save(None), &text("丙", "见 [[乙]]"), "claude-ai", "", &local).unwrap();
    let merge = |revs: [Option<&str>; 2]| store_seen(&dir, &studio, Edit::Merge { keep: &keep.id, drop: &drop.id }, &text("甲", "合起来").replace("confidence", &format!("supersedes: {}\nconfidence", drop.id)),
        Seen::Tool { rev: revs[0], drop: revs[1] }, "claude-ai", "", &local, &NEVER);
    let (a, b) = (keep.rev.as_deref().unwrap(), drop.rev.as_deref().unwrap());
    for (revs, targets) in [([None, None], vec![&keep.id, &drop.id]), ([Some(a), None], vec![&drop.id]), ([Some("0"), Some(b)], vec![&keep.id])] {
        let Err(EditError::Conflict(off)) = merge(revs) else { panic!("该退回") };
        assert_eq!(std::iter::once(&*off).chain(&off.also).map(|c| &c.target).collect::<Vec<_>>(), targets);
        assert!(targets.iter().all(|id| off.message().contains(id.as_str())));
        assert!(studio.abs(&drop.path).unwrap().exists());
    }
    let done = merge([Some(a), Some(b)]).unwrap();
    assert_eq!(done.changed, [linked.path.as_str()]);
    let logs = || log_list(&studio, 100).unwrap();
    let count = logs().len();
    for revs in [[Some(a), Some(b)], [None, None]] {
        let again = merge(revs).unwrap();
        assert_eq!((again.log_id, again.rev, again.changed), (None, done.rev.clone(), done.changed.clone()));
    }
    assert_eq!(logs().len(), count);
    // 并好以后又改过：不再并一次，也不说找不到
    let later = store(&dir, &studio, Edit::Save(Some(&keep.id)), &text("甲", "又改了"), "pith", "", &local).unwrap();
    for (rev, changes) in [(Some(a), Some(vec!["-原稿".to_string(), "+又改了".into()])), (None, None)] {
        let Err(EditError::Conflict(off)) = merge([rev, Some(b)]) else { panic!("该退回") };
        assert!(off.message().contains("已经并进") && off.message().contains("pith_save_note"), "{}", off.message());
        assert_eq!((&off.target, Some(&off.rev), off.by.as_str(), off.changes), (&keep.id, later.rev.as_ref(), "pith", changes));
    }
    for entry in &logs()[..2] {
        assert!(log_undo(&dir, &studio, &entry.entry.id).unwrap());
    }
    fs::remove_file(studio.abs(&drop.path).unwrap()).unwrap();
    assert!(matches!(merge([Some(a), Some(b)]), Err(EditError::Missing)));
}

/// 标取代改的是新笔记，核它的版本；已经标过的不带也算成功
#[test]
fn superseding_checks_the_new_note() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-supersede-rev");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |claim: &str| store(&dir, &studio, Edit::Save(None), &note(claim, "## 结论\n## 依据"), "claude-ai", "", &local).unwrap();
    let (old, new) = (save("旧"), save("新"));
    let mark = |rev: Option<&str>| super::supersede(&dir, &studio, &new.id, &old.id, Seen::Tool { rev, drop: None }, "claude-ai", None, &NEVER);
    for rev in [None, old.rev.as_deref()] {
        assert!(matches!(mark(rev), Err(EditError::Conflict(c)) if c.target == new.id && Some(&c.rev) == new.rev.as_ref()));
    }
    let (path, log, rev) = mark(new.rev.as_deref()).unwrap();
    assert!(log.is_some());
    assert_eq!(rev, form::rev(&fs::read_to_string(studio.abs(&path).unwrap()).unwrap()));
    for seen in [None, new.rev.as_deref()] {
        assert_eq!(mark(seen).unwrap(), (path.clone(), None, rev.clone()));
    }
}

/// 改名的双链不动代码：围栏、行内的，和问卷里站主填的话
#[test]
fn renaming_leaves_links_inside_code_alone() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-rename-code");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let saved = store(&dir, &studio, Edit::Save(None), &note("旧名", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let text = "---\nform: survey\ntitle: 问\n---\n见 [[旧名]]，写法是 `[[旧名]]`。\n\n- 一层\n    - 二层 [[旧名|看]]\n\n      ```md\n      [[旧名]]\n      ```\n\n### 想法（文字）\n\n```answer\n别动 [[旧名]]\n```\n\n    [[旧名]]\n";
    let other = studio.notes().join("问.md");
    fs::write(&other, text).unwrap();
    store(&dir, &studio, Edit::Save(Some(&saved.id)), &note("新名", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    assert_eq!(fs::read_to_string(&other).unwrap(), text.replacen("见 [[旧名]]", "见 [[新名]]", 1).replace("[[旧名|看]]", "[[新名|看]]"));
}

/// 改名写到一半，外部编辑器又存回了原处：这回作罢，他存的留着，原件另存
#[test]
fn a_rename_never_covers_what_was_saved_at_the_old_path() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-rename-race");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let saved = store(&dir, &studio, Edit::Save(None), &note("旧名", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let old = studio.abs(&saved.path).unwrap();
    let before = fs::read_to_string(&old).unwrap();
    let at = old.clone();
    undo::BEFORE_CAPTURE.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::write(at, "外面刚存的").unwrap())));
    let err = store(&dir, &studio, Edit::Save(Some(&saved.id)), &note("新名", "## 结论\n## 依据"), "pith", "", &local).unwrap_err();
    assert!(matches!(err, EditError::Failed(ref e) if e.contains("回滚冲突")), "{err:?}");
    assert_eq!(fs::read_to_string(&old).unwrap(), "外面刚存的");
    assert!(!studio.notes().join("新名.md").exists());
    let kept = fs::read_dir(studio.notes()).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains(".rollback-")).unwrap().path();
    assert_eq!(fs::read_to_string(kept).unwrap(), before);
    assert_eq!(log_list(&studio, 10).unwrap().len(), 1);
}

/// 记不成日志要回滚时，刚写的那份已经被外面改过：留着改过的
#[test]
fn rolling_back_keeps_a_new_file_someone_edited() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-rollback-new");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let (target, blocker) = (studio.notes().join("甲.md"), studio.notes().join("多出来的.md"));
    let at = target.clone();
    // 多出一个文件，快照对不上，这回就写不成
    undo::BEFORE_CAPTURE.with(|hook| *hook.borrow_mut() = Some(Box::new(move || {
        fs::write(at, "接着改的").unwrap();
        fs::write(blocker, "别的").unwrap();
    })));
    assert!(store(&dir, &studio, Edit::Save(None), &note("甲", "## 结论\n## 依据"), "pith", "", &local).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "接着改的");
}

/// 不能对调的盘：换之前、挪开以后外面存的都不盖掉
#[test]
fn without_swap_a_changed_file_is_never_covered() {
    let dir = temp_dir("notes-put-aside");
    let (new, target) = (dir.join(".new.tmp"), dir.join("target.md"));
    // `._` 开头的是系统在 exFAT 上给扩展属性放的
    let names = || fs::read_dir(&*dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).filter(|n| !n.starts_with("._")).collect::<std::collections::BTreeSet<_>>();
    let put = |there: &str, meanwhile: Option<&'static str>| {
        fs::write(&new, "新的").unwrap();
        fs::write(&target, there).unwrap();
        if let Some(text) = meanwhile {
            let at = target.clone();
            super::MIDWAY.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::write(at, text).unwrap())));
        }
        (super::put_aside(&new, &target, "旧的").unwrap() == Put::Done, fs::read_to_string(&target).unwrap())
    };
    assert_eq!(put("旧的", None), (true, "新的".into()));
    assert_eq!(fs::read_to_string(&new).unwrap(), "旧的");
    assert_eq!(put("别人刚存的", None), (false, "别人刚存的".into()));
    assert_eq!(put("旧的", Some("挪开后存的")), (false, "挪开后存的".into()));
    assert_eq!(names().len(), 2);
    // 前后存了两回：后一回在原处，前一回另存
    assert_eq!(put("前一回", Some("后一回")), (false, "后一回".into()));
    let kept = names().into_iter().find(|n| n.starts_with("target.md.rollback-")).unwrap();
    assert_eq!(fs::read_to_string(dir.join(kept)).unwrap(), "前一回");
    // 换好了、旧的那份收拾不成：算换好了，不报没写成
    fs::write(&new, "新的").unwrap();
    fs::write(&target, "旧的").unwrap();
    let flag = |on: u32| assert_eq!(unsafe { libc::chflags(std::ffi::CString::new(new.to_str().unwrap()).unwrap().as_ptr(), on) }, 0);
    flag(libc::UF_IMMUTABLE);
    let done = super::put_aside(&new, &target, "旧的");
    flag(0);
    assert_eq!((done.unwrap(), fs::read_to_string(&target).unwrap()), (Put::Done, "新的".into()));
    assert!(!new.with_extension("old").exists());
}

/// 改名写到一半，新名字那份被外面改了：他改的留着，原件放回旧名字，报错里写明在哪
#[test]
fn a_failed_rename_restores_the_original_beside_an_edited_new_file() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-rename-edited");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let saved = store(&dir, &studio, Edit::Save(None), &note("旧名", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let (old, new) = (studio.abs(&saved.path).unwrap(), studio.notes().join("新名.md"));
    let before = fs::read_to_string(&old).unwrap();
    let at = new.clone();
    undo::BEFORE_CAPTURE.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::write(at, "外面改的").unwrap())));
    let err = store(&dir, &studio, Edit::Save(Some(&saved.id)), &note("新名", "## 结论\n## 依据"), "pith", "", &local).unwrap_err();
    assert!(matches!(err, EditError::Failed(ref e) if e.contains("新名.md")), "{err:?}");
    assert_eq!((fs::read_to_string(&old).unwrap(), fs::read_to_string(&new).unwrap()), (before, "外面改的".into()));
    assert!(fs::read_dir(studio.root.join(".pith")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".write-")));
}

/// 原地换之前外面把文件移走了：没换成，不在原处再补一份旧的
#[test]
fn a_file_moved_away_before_the_swap_is_not_brought_back() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-moved-away");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let saved = store(&dir, &studio, Edit::Save(None), &note("甲", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let (old, new) = (studio.abs(&saved.path).unwrap(), studio.notes().join("外面改的名.md"));
    let before = fs::read_to_string(&old).unwrap();
    let (from, to) = (old.clone(), new.clone());
    super::BEFORE_PUT.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::rename(from, to).unwrap())));
    assert!(store(&dir, &studio, Edit::Save(Some(&saved.id)), &note("甲", "## 结论\n改了\n## 依据"), "pith", "", &local).is_err());
    assert!(!old.exists());
    assert_eq!(fs::read_to_string(&new).unwrap(), before);
    assert_eq!(fs::read_dir(studio.notes()).unwrap().count(), 1);
}

/// 没带版本的改稿、跟着改双链的别篇、标取代：读完到写之前外面存的都不盖
#[test]
fn edits_without_a_rev_still_check_what_they_read() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-expected");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |id, claim: &str, body: &str| store(&dir, &studio, Edit::Save(id), &note(claim, body), "pith", "", &local);
    let one = save(None, "甲", "## 结论\n## 依据").unwrap();
    let two = save(None, "乙", "## 结论\n见 [[甲]]\n## 依据").unwrap();
    let meanwhile = |path: &str| {
        let at = studio.abs(path).unwrap();
        super::AFTER_SNAPSHOT.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::write(at, "外面刚存的").unwrap())));
    };
    let disk = |path: &str| fs::read_to_string(studio.abs(path).unwrap()).unwrap();
    let kept = [disk(&one.path), disk(&two.path)];
    meanwhile(&one.path);
    assert!(save(Some(&one.id), "甲", "## 结论\n改了\n## 依据").is_err());
    assert_eq!(disk(&one.path), "外面刚存的");
    fs::write(studio.abs(&one.path).unwrap(), &kept[0]).unwrap();
    meanwhile(&two.path);
    assert!(save(Some(&one.id), "甲改名", "## 结论\n## 依据").is_err());
    assert_eq!((disk(&one.path), disk(&two.path)), (kept[0].clone(), "外面刚存的".into()));
    fs::write(studio.abs(&two.path).unwrap(), &kept[1]).unwrap();
    meanwhile(&two.path);
    assert!(super::supersede(&dir, &studio, &two.id, &one.id, Seen::Unasked, "pith", None, &NEVER).is_err());
    assert_eq!(disk(&two.path), "外面刚存的");
}

/// 外部编辑器早就开着原文件，换完才原地写进来：写的是换下来的那份，不能跟着删
#[test]
fn a_write_into_the_replaced_file_is_kept() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-late-in-place");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let saved = store(&dir, &studio, Edit::Save(None), &note("甲", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let path = studio.abs(&saved.path).unwrap();
    let mut open = fs::OpenOptions::new().write(true).truncate(false).open(&path).unwrap();
    super::BEFORE_CLEANUP.with(|hook| *hook.borrow_mut() = Some(Box::new(move || {
        use std::io::Write;
        open.set_len(0).unwrap();
        open.write_all("编辑器原地存的".as_bytes()).unwrap();
    })));
    let out = store(&dir, &studio, Edit::Save(Some(&saved.id)), &note("甲", "## 结论\n改了\n## 依据"), "pith", "", &local);
    assert!(fs::read_to_string(&path).unwrap().contains("改了"));
    let kept = fs::read_dir(path.parent().unwrap()).unwrap().map(|e| e.unwrap().path()).find(|p| p != &path).expect("换下来的那份留着");
    assert_eq!(fs::read_to_string(&kept).unwrap(), "编辑器原地存的");
    assert!(format!("{:?}", out.unwrap_err()).contains(kept.file_name().unwrap().to_str().unwrap()));
    // 写进去的那一回照常记着、撤得回
    assert_eq!(log_list(&studio, 100).unwrap().len(), 2);
}

/// 改名、合并删掉的也一样：编辑器写进挪走的原件，另存在旁边、说清在哪；这一回照样撤得回
#[test]
fn a_write_into_a_moved_original_is_kept() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-late-moved");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |claim: &str| store(&dir, &studio, Edit::Save(None), &note(claim, "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let (one, two) = (save("甲"), save("乙"));
    let disk = || fs::read_dir(studio.notes()).unwrap().map(|e| e.unwrap()).map(|e| (e.file_name().into_string().unwrap(), fs::read_to_string(e.path()).unwrap())).collect::<std::collections::BTreeMap<_, _>>();
    let before = disk();
    for (edit, claim, gone, left) in [
        (Edit::Save(Some(&one.id)), "丙", &one.path, "丙.md.rollback-"),
        (Edit::Merge { keep: &one.id, drop: &two.id }, "甲", &two.path, "乙.md.rollback-"),
    ] {
        let mut open = fs::OpenOptions::new().write(true).open(studio.abs(gone).unwrap()).unwrap();
        super::BEFORE_CLEANUP.with(|hook| *hook.borrow_mut() = Some(Box::new(move || {
            use std::io::Write;
            open.set_len(0).unwrap();
            open.write_all("编辑器刚存的".as_bytes()).unwrap();
        })));
        let Err(EditError::Failed(why)) = store(&dir, &studio, edit, &note(claim, "## 结论\n## 依据"), "pith", "", &local) else { panic!("该说另存在哪") };
        let after = disk();
        let (name, text) = after.iter().find(|(name, _)| name.starts_with(left)).expect("另存的那份");
        assert_eq!(text, "编辑器刚存的");
        assert!(why.contains(name.as_str()) && !studio.abs(gone).unwrap().exists(), "{why}");
        fs::remove_file(studio.notes().join(name)).unwrap();
        assert!(log_undo(&dir, &studio, &log_list(&studio, 1).unwrap()[0].entry.id).unwrap());
        assert_eq!(disk(), before);
    }
    assert!(fs::read_dir(studio.root.join(".pith")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".write-")));
}

/// 认回时给的版本就是比过的那一份：比完外面又改的，下一次照样撞上
#[test]
fn a_recognized_retry_returns_the_rev_it_compared() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-recognized-rev");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |id, body: &str, rev| store_seen(&dir, &studio, Edit::Save(id), &note("甲", &format!("## 结论\n{body}\n## 依据")), Seen::tool(rev, None), "claude-ai", "", &local, &NEVER);
    let first = save(None, "原稿", None).unwrap();
    let at = studio.abs(&first.path).unwrap();
    let outside = fs::read_to_string(&at).unwrap().replace("原稿", "站主刚改的");
    let (file, text) = (at.clone(), outside.clone());
    super::RECOGNIZED.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::write(file, text).unwrap())));
    let again = save(None, "原稿", None).unwrap();
    assert_eq!((&again.id, &again.rev, again.log_id), (&first.id, &first.rev, None));
    assert!(matches!(save(Some(&first.id), "接着改", again.rev.as_deref()), Err(EditError::Conflict(_))));
    assert_eq!(fs::read_to_string(&at).unwrap(), outside);
}

/// 核对过以后、写的那一刻才变的，也报冲突：改的那篇、被并的那篇、标取代的；跟着改链接的那篇变了，说照原样再交
#[test]
fn a_change_while_writing_is_a_conflict() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-raced");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let text = |claim: &str, body: &str| note(claim, &format!("## 结论\n{body}\n## 依据"));
    let save = |claim: &str, body: &str| store(&dir, &studio, Edit::Save(None), &text(claim, body), "pith", "", &local).unwrap();
    let (one, two, linked) = (save("甲", "原稿"), save("乙", "原稿"), save("丙", "见 [[甲]]"));
    let (a, b) = (one.rev.as_deref(), two.rev.as_deref());
    let edit = |edit, claim: &str, seen| store_seen(&dir, &studio, edit, &text(claim, "新稿"), seen, "claude-ai", "", &local, &NEVER).map(|_| ());
    let raced = |path: &str, from: &str, run: &dyn Fn() -> Result<(), EditError>| {
        let at = studio.abs(path).unwrap();
        let before = fs::read_to_string(&at).unwrap();
        let (file, now) = (at.clone(), before.replace(from, "外面刚存的"));
        super::AFTER_SNAPSHOT.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::write(file, now).unwrap())));
        let Err(EditError::Conflict(off)) = run() else { panic!("该是冲突") };
        let now = fs::read_to_string(&at).unwrap();
        assert!(now.contains("外面刚存的"));
        assert_eq!((off.path.as_deref(), &off.rev), (Some(path), &form::rev(&now)));
        assert!(off.by.contains("Pith 以外") && off.also.is_empty() && !off.message().contains("找不到你读的"), "{}", off.message());
        fs::write(&at, before).unwrap();
        off
    };
    let off = raced(&one.path, "原稿", &|| edit(Edit::Save(Some(&one.id)), "甲", Seen::tool(a, None)));
    assert_eq!((&off.target, off.changes.unwrap()), (&one.id, vec!["-原稿".to_string(), "+外面刚存的".into()]));
    let off = raced(&two.path, "原稿", &|| edit(Edit::Merge { keep: &one.id, drop: &two.id }, "甲", Seen::tool(a, b)));
    assert_eq!(off.target, two.id);
    let off = raced(&two.path, "原稿", &|| super::supersede(&dir, &studio, &two.id, &one.id, Seen::tool(b, None), "claude-ai", None, &NEVER).map(|_| ()));
    assert_eq!(off.target, two.id);
    let off = raced(&linked.path, "见", &|| edit(Edit::Save(Some(&one.id)), "甲改名", Seen::tool(a, None)));
    assert!(off.message().contains("照原样再交一次"), "{}", off.message());
    assert!(studio.abs(&one.path).unwrap().exists() && log_list(&studio, 100).unwrap().len() == 3);
    edit(Edit::Save(Some(&one.id)), "甲改名", Seen::tool(a, None)).unwrap();
}

/// 合并认回只认记下的那一篇：`keep` 自己改名前的路径、没记被并是谁的旧日志都不算；没编号的照路径认
#[test]
fn a_finished_merge_is_only_recognized_for_the_note_it_dropped() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-merged-who");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let keep = store(&dir, &studio, Edit::Save(None), &note("甲", "## 结论\n## 依据"), "pith", "", &local).unwrap();
    fs::write(studio.notes().join("外面的.md"), "# 外面放的").unwrap();
    let merge = |drop: &str| store(&dir, &studio, Edit::Merge { keep: &keep.id, drop }, &note("丙", "## 结论\n合起来\n## 依据"), "pith", "", &local);
    let done = merge("Notes/外面的.md").unwrap();
    assert!(done.log_id.is_some());
    assert_eq!(log_list(&studio, 1).unwrap()[0].entry.merged.as_deref(), Some("Notes/外面的.md"));
    assert_eq!(merge("Notes/外面的.md").unwrap().log_id, None);
    assert!(matches!(merge(&keep.path), Err(EditError::Missing)));
    let log = studio.root.join(".pith/log.jsonl");
    let old = fs::read_to_string(&log).unwrap().replace(",\"merged\":\"Notes/外面的.md\"", "");
    assert!(!old.contains("\"merged\""));
    fs::write(&log, old).unwrap();
    assert!(matches!(merge("Notes/外面的.md"), Err(EditError::Missing)));
}

/// 一篇能取代几篇：标取代接在后面，原来的不丢；存笔记收一串，照原样再存认回
#[test]
fn a_note_can_supersede_several() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-supersede-several");
    let studio = Studio::new(dir.join("Studio"));
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |edit, text: &str| store(&dir, &studio, edit, text, "pith", "", &local);
    let plain = |claim: &str| save(Edit::Save(None), &note(claim, "## 结论\n## 依据")).unwrap().id;
    let (new, a, b, c) = (plain("新"), plain("甲"), plain("乙"), plain("丙"));
    let mark = |old: &str| supersede(&dir, &studio, &new, old, Seen::Unasked, "pith", None, &NEVER);
    let of = |id: &str| scan(&studio).unwrap().into_iter().find(|n| n.id.as_deref() == Some(id)).unwrap();
    mark(&a).unwrap();
    assert_eq!(of(&new).fields["supersedes"].as_str(), Some(a.as_str()), "只有一个就不写成一串");
    mark(&b).unwrap();
    assert_eq!(of(&new).supersedes, [a.clone(), b.clone()]);
    assert!(mark(&a).unwrap().1.is_none(), "标过的不再写");
    assert_eq!(of(&new).fields["edits"].as_i64(), Some(3));

    let text = superseding("新", &format!("[{a}, {b}, {c}, {b}]"));
    let saved = save(Edit::Save(Some(&new)), &text).unwrap();
    assert!(saved.warnings.is_empty(), "{:?}", saved.warnings);
    assert_eq!(of(&new).supersedes, [a.clone(), b.clone(), c.clone()]);
    let edits = of(&new).fields["edits"].clone();
    assert_eq!(save(Edit::Save(None), &text).unwrap().id, new, "照原样再存认回");
    assert_eq!(of(&new).fields["edits"], edits);
    assert!(matches!(save(Edit::Save(Some(&c)), &superseding("丙", &format!("[{a}, {new}]"))), Err(EditError::Rejected(ref why)) if why.contains("互相取代")), "一串里有一个绕回来也拦");
    assert!(save(Edit::Save(None), &superseding("另", &format!("[{a}, n-20200101-0001]"))).unwrap().warnings.iter().any(|w| w.contains("n-20200101-0001")));
    assert!(matches!(save(Edit::Save(None), &superseding("数", "[1, 2]")), Err(EditError::Rejected(ref why)) if why.contains("supersedes")));
    assert!(matches!(save(Edit::Save(None), &superseding("行", &format!("[\"{a}\\n{b}\"]"))), Err(EditError::Rejected(ref why)) if why.contains("supersedes")), "一项里塞两个");
    // 合并：全文里写着被并的和留下的都去掉，别的留着
    save(Edit::Merge { keep: &new, drop: &b }, &superseding("新", &format!("[{a}, {b}, {c}]"))).unwrap();
    assert_eq!(of(&new).supersedes, [a, c]);
}

/// 合并时别篇的 `supersedes` 一起改，写成一串的也改，改完重了的只留一个
#[test]
fn merging_rewrites_supersedes_lists() {
    if !undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("notes-supersedes-list");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |claim: &str| store(&dir, &studio, Edit::Save(None), &note(claim, "## 结论\n## 依据"), "pith", "", &local).unwrap();
    let (keep, drop, other, one, both) = (save("甲"), save("乙"), save("丙"), save("丁"), save("戊"));
    let list = |path: &str, ids: &[&str]| {
        let at = studio.abs(path).unwrap();
        let ids: String = ids.iter().map(|id| format!("\n  - {id}")).collect();
        fs::write(&at, fs::read_to_string(&at).unwrap().replacen("\nclient:", &format!("\nsupersedes:{ids}\nclient:"), 1)).unwrap();
    };
    list(&one.path, &[&drop.id, &other.id]);
    list(&both.path, &[&keep.id, &other.id, &drop.id]);
    let merged = store(&dir, &studio, Edit::Merge { keep: &keep.id, drop: &drop.id }, &note("甲", "## 结论\n合起来\n## 依据"), "pith", "", &local).unwrap();
    assert_eq!(merged.changed.len(), 2);
    let notes = scan(&studio).unwrap();
    for path in [&one.path, &both.path] {
        let found = notes.iter().find(|n| studio.rel(&n.path).as_ref() == Some(path)).unwrap();
        assert_eq!(found.supersedes, [keep.id.clone(), other.id.clone()]);
    }
}
