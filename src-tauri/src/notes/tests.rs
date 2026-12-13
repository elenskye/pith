use super::*;
use crate::db::tests::temp_dir;

#[test]
fn studio_write_lock_serializes_independent_file_descriptors() {
    let dir = temp_dir("studio-flock");
    let studio = Studio::new(dir.join("Studio"));
    let first = WriteGuard::take(&studio).unwrap();
    let second = OpenOptions::new().write(true).open(studio.root.join(".pith/write.lock")).unwrap();
    let error = flock(&second, libc::LOCK_EX | libc::LOCK_NB).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    drop(first);
    flock(&second, libc::LOCK_EX | libc::LOCK_NB).unwrap();
}

fn draft(claim: &str, body: &str) -> Draft {
    Draft { claim: claim.into(), confidence: "中".into(), body: body.into(), ..Default::default() }
}

#[test]
fn required_headings_and_confidence() {
    let dir = temp_dir("notes-required");
    let studio = Studio::new(dir.join("Studio"));
    for (body, missing) in [
        ("## 依据\n一条证据", "结论"),
        ("# Conclusion\nA finding", "依据"),
        ("## 结论\n```md\n# 依据\n```", "依据"),
        ("##结论\n## 依据", "结论"),
    ] {
        let err = save_draft(&dir, &studio, draft("发现", body), "pith", "").unwrap_err();
        assert!(err.contains(missing), "{err}");
    }
    let body = "## 结论\n## 依据";
    assert!(save_draft(&dir, &studio, draft("", body), "pith", "").unwrap_err().contains("claim"));
    let invalid = Draft { confidence: "较高".into(), ..draft("发现", body) };
    assert!(save_draft(&dir, &studio, invalid, "pith", "").unwrap_err().contains("高、中或低"));
    assert!(log_list(&studio, 100).unwrap().is_empty());
}

#[test]
fn chinese_and_english_length_boundaries() {
    let dir = temp_dir("notes-length");
    let studio = Studio::new(dir.join("Studio"));
    for (index, (count, body, warning, rejected)) in [
        (600, format!("# 结论\n## 依据\n{}", "字".repeat(596)), false, false),
        (601, format!("# 结论\n## 依据\n{} word", "字".repeat(596)), true, false),
        (1200, format!("# 结论\n## 依据\n{}", "字".repeat(1196)), true, false),
        (1201, format!("# 结论\n## 依据\n{}", "字".repeat(1197)), false, true),
        (400, format!("# Conclusion\n## Evidence\n{}", "word ".repeat(398)), false, false),
        (401, format!("# Conclusion\n## Evidence\n{}", "word ".repeat(399)), true, false),
        (800, format!("# Conclusion\n## Evidence\n{}", "word ".repeat(798)), true, false),
        (801, format!("# Conclusion\n## Evidence\n{}", "word ".repeat(799)), false, true),
    ].into_iter().enumerate() {
        let result = save_draft(&dir, &studio, draft(&format!("长度 {index}"), &body), "pith", "");
        if rejected {
            assert!(result.unwrap_err().contains("超过硬上限 1"), "{count}");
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
    let dir = temp_dir("notes-fields");
    let studio = Studio::new(dir.join("Studio"));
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
    let saved = save(&dir, &studio, text, "pith", "填错了").unwrap();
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
    assert_eq!(fields["model"].as_str(), Some("unknown"));
    assert_eq!(fields["edits"].as_i64(), Some(1));
    let created = fields["created"].as_str().unwrap();
    assert_eq!(created, fields["updated"].as_str().unwrap());
    assert_eq!(created.len(), 22);
    assert_eq!(created[..10].replace('-', ""), id_parts(&saved.id).unwrap().0);
    assert_eq!(head.lines().map(|line| line.split_once(':').unwrap().0).collect::<Vec<_>>(),
        ["id", "claim", "answers", "as_of", "confidence", "sources", "supersedes", "client", "model", "created", "updated", "edits"]);
    assert!(head.contains("answers: [\"是什么\"]"));
    assert!(head.contains("as_of: \"2024\""));
    assert!(head.contains("sources: [\"W3\",\"C1\",\"P5\",\"P6\",\"P7\",\"C2\"]"));
    assert_eq!(model_name(" Claude-Opus-5-5-20261211@default "), "claude-opus-5-5");
    assert_eq!(model_name("gemini-4-neon"), "gemini-4-neon");
    assert_eq!(model_name("GPT-6.3-ASTRA"), "gpt-6.3-astra");
    assert_eq!(model_name(""), "unknown");
}

#[test]
fn ids_and_claim_file_names() {
    let dir = temp_dir("notes-names");
    let studio = Studio::new(dir.join("Studio"));
    let body = "## 结论\n## 依据";
    let claim = " .甲/\\:*?\"<>|\u{0001}   乙. ";
    let first = save_draft(&dir, &studio, draft(claim, body), "pith", "").unwrap();
    let second = save_draft(&dir, &studio, draft(claim, body), "pith", "").unwrap();
    let third = save_draft(&dir, &studio, draft(claim, body), "pith", "").unwrap();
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
    let saved = save_draft(&dir, &studio, draft(&"a".repeat(105), body), "pith", "").unwrap();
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
    let saved = save(&data, &studio, "---\nclaim: 旧名\nconfidence: 高\n---\n## 结论\n## 依据\n原文 [P5]", "pith", "claude-opus-4-1").unwrap();
    let before = fs::read_to_string(studio.abs(&saved.path).unwrap()).unwrap();
    let related = studio.notes().join("别篇.md");
    let link_body = format!("## 相关\n[[旧名]] [[旧名|显示字]] [[{}]] [[旧名补充]]\n", saved.id);
    fs::write(&related, &link_body).unwrap();
    let rejected = update_draft(&data, &studio, &saved.id, draft("新名", "## Evidence"), "pith", "").unwrap_err();
    assert!(rejected.contains("结论"));

    let updated = update(&data, &studio, &saved.id, "---\nclaim: 新名\nconfidence: 中\n---\n# Conclusion\n# Evidence\n新区间 [P6]", "codex", "gpt-6.2-sol").unwrap();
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
    assert!(log_undo(&data, &studio, &entry).unwrap_err().contains("已经撤回"));
}
