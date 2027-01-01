use super::*;
use crate::db::tests::temp_dir;
use crate::local::{LocalModels, Mode};
use crate::notes::{Edit, log_list as list, log_undo};

const TODO: &str = "---\nform: todo\ntitle: 搬家\ndue: 2027-01-29\n---\n先看这里。\n\n## 证件 @2027-01-10\n- [ ] **问人事**要不要清税 @2027-01-05\n  - 连工资一起问\n\n  ```\n  - [ ] 围栏里的不算\n  ```\n- [x] 下载证明\n  - [ ] 在读证明\n\n## 银行\n> 长期保留\n\n- [ ] 测短信\n\n不用专门销户。\n";
const SURVEY: &str = "---\nform: survey\ntitle: 首页怎么排\n---\n## 布局\n先看两题。\n\n### 首屏放什么（单选）\n说明一句。\n\n- [ ] 输入框（建议）\n  打开就能问\n- [ ] 最近的对话\n\n### 要哪几样（多选，最多 2 个）\n- [ ] 导图（建议）\n- [ ] 报告（建议）\n- [ ] 演示\n\n## 取舍\n### 哪些这次做（矩阵）\n| | 这次 | 以后 |\n| --- | --- | --- |\n| 搜 \\| 索 | [ ] 建议 | [ ] |\n| 提醒 | [ ] | [ ] |\n\n### 还想说的（文字）\n可不填。\n";

fn body(text: &str) -> &str { split_head(text).unwrap().1 }
fn form(text: &str) -> Form {
    let (head, body) = split_head(text).unwrap();
    read(&yaml(head).unwrap(), body).unwrap()
}
fn items(f: &Form) -> Vec<&Item> {
    f.groups.iter().flat_map(|g| &g.blocks).filter_map(|b| match b { Block::Item(i) => Some(i), _ => None }).collect()
}
fn fill_now(dir: &Path, studio: &Studio, path: &str, f: &Fill) -> Result<(), String> {
    let text = std::fs::read_to_string(studio.abs(path).unwrap()).unwrap_or_default();
    fill(dir, studio, path, &rev(&text), f).map(|_| ())
}
fn put(text: &str, fill: Fill) -> String { filled(text, &fill, "2026-12-23T17:00+08:00").unwrap().unwrap() }

#[test]
fn a_todo_keeps_groups_dates_details_and_loose_text() {
    let f = form(TODO);
    assert_eq!((f.kind, f.due.as_deref(), f.done, f.total), (Kind::Todo, Some("2027-01-29"), 1, 4));
    assert_eq!(f.groups.iter().map(|g| (g.title.as_str(), g.due.as_deref(), g.done, g.total)).collect::<Vec<_>>(),
        [("", None, 0, 0), ("证件", Some("2027-01-10"), 1, 3), ("银行", None, 0, 1)]);
    let all = items(&f);
    assert_eq!(all.iter().map(|i| (i.text.as_str(), i.depth, i.on)).collect::<Vec<_>>(),
        [("**问人事**要不要清税", 0, false), ("下载证明", 0, true), ("在读证明", 1, false), ("测短信", 0, false)]);
    assert_eq!(all[0].due.as_deref(), Some("2027-01-05"));
    assert_eq!(all[0].detail, "- 连工资一起问\n\n```\n- [ ] 围栏里的不算\n```");
    let loose: Vec<_> = f.groups.iter().flat_map(|g| &g.blocks).filter_map(|b| match b { Block::Text(t) => Some(t.as_str()), _ => None }).collect();
    assert_eq!(loose, ["先看这里。", "> 长期保留", "不用专门销户。"]);
    assert!(due_of("别的 @2027-02-30").1.is_none());
}

#[test]
fn ticking_changes_one_character() {
    let new = put(TODO, Fill::Tick { n: 2, label: "在读证明".into(), on: true });
    assert_eq!(body(&new), body(TODO).replace("  - [ ] 在读证明", "  - [x] 在读证明"));
    assert!(new.contains("updated: \"2026-12-23T17:00+08:00\"\n"));
    assert_eq!(body(&put(&new, Fill::Tick { n: 2, label: "在读证明".into(), on: false })), body(TODO));
    // 换行是 CRLF 的也只动那一个字
    let crlf = body(TODO).replace('\n', "\r\n");
    assert_eq!(fill_body(Kind::Todo, "搬家", &crlf, &Fill::Tick { n: 3, label: "测短信".into(), on: true }).unwrap(), crlf.replace("- [ ] 测短信", "- [x] 测短信"));
    // 位置上换成了别的事：不写
    assert_eq!(filled(TODO, &Fill::Tick { n: 1, label: "在读证明".into(), on: true }, "").unwrap_err(), MOVED);
    // 本来就是这样：不写
    assert!(filled(TODO, &Fill::Tick { n: 1, label: "下载证明".into(), on: true }, "").unwrap().is_none());
}

#[test]
fn a_survey_reads_every_kind_of_question() {
    let f = form(SURVEY);
    assert_eq!((f.kind, f.done, f.total, f.pages.len()), (Kind::Survey, 0, 3, 2));
    assert_eq!(f.pages[0].lead, "先看两题。");
    let q = &f.pages[0].questions[0];
    assert_eq!((q.title.as_str(), q.ask, q.hint.as_str()), ("首屏放什么", Ask::Single, "说明一句。"));
    assert_eq!((q.options[0].text.as_str(), q.options[0].rec, q.options[0].detail.as_str()), ("输入框", true, "打开就能问"));
    let q = &f.pages[0].questions[1];
    assert_eq!((q.title.as_str(), q.ask, q.max), ("要哪几样", Ask::Multi, Some(2)));
    let q = &f.pages[1].questions[0];
    assert_eq!((q.ask, q.scale.as_slice(), q.rows[0].text.as_str()), (Ask::Matrix, ["这次".to_string(), "以后".to_string()].as_slice(), "搜 | 索"));
    assert!(q.rows[0].cells[0].unwrap().rec && !q.rows[0].cells[1].unwrap().rec);
    assert_eq!((f.pages[1].questions[1].ask, f.pages[1].questions[1].hint.as_str()), (Ask::Text, "可不填。"));
}

#[test]
fn picking_follows_the_kind_of_question() {
    let one = put(SURVEY, Fill::Pick { q: 0, n: 0, label: "输入框".into(), on: true });
    let two = put(&one, Fill::Pick { q: 0, n: 1, label: "最近的对话".into(), on: true });
    assert_eq!(form(&two).pages[0].questions[0].options.iter().map(|o| o.on).collect::<Vec<_>>(), [false, true]);
    let full = ["导图", "报告"].iter().enumerate().fold(two, |t, (n, l)| put(&t, Fill::Pick { q: 1, n, label: l.to_string(), on: true }));
    assert_eq!(filled(&full, &Fill::Pick { q: 1, n: 2, label: "演示".into(), on: true }, "").unwrap_err(), "最多选 2 个。");
    let cell = |t: &str, col| put(t, Fill::Cell { q: 2, row: 0, col, label: "搜 | 索".into(), on: true });
    let moved = cell(&cell(&full, 0), 1);
    assert!(moved.contains("| 搜 \\| 索 | [ ] 建议 | [x] |"), "{moved}");
    assert_eq!((form(&moved).done, form(&moved).total), (2, 3), "矩阵要每行都选才算答了");
}

#[test]
fn answers_and_page_notes_round_trip() {
    let say = |t: &str, text: &str| filled(t, &Fill::Answer { q: 3, label: "还想说的".into(), text: text.into() }, "now").unwrap();
    let tricky = "## 不是标题\n- [ ] 不是选项\n```js\n1\n```\n\n末尾";
    let one = say(SURVEY, tricky).unwrap();
    let f = form(&one);
    assert_eq!((f.pages.len(), f.pages[1].questions[1].answer.as_str()), (2, tricky));
    assert_eq!(form(&say(&one, "短").unwrap()).pages[1].questions[1].answer, "短");
    let gone = say(&one, "  \n").unwrap();
    assert_eq!(body(&gone).trim_end(), body(SURVEY).trim_end());

    let note = |t: &str, page, label: &str, text: &str| put(t, Fill::Note { page, label: label.into(), text: text.into() });
    let both = note(&note(&one, 0, "布局", "第一页的话"), 1, "取舍", "第二页的话");
    let f = form(&both);
    assert_eq!(f.pages.iter().map(|p| (p.note.as_str(), p.questions.len())).collect::<Vec<_>>(), [("第一页的话", 2), ("第二页的话", 2)]);
    let changed = note(&both, 0, "布局", "改过");
    assert_eq!(form(&changed).pages[0].note, "改过");
    assert_eq!(form(&changed).pages[1].title, "取舍");
    let cleared = note(&changed, 0, "布局", "");
    assert!(form(&cleared).pages[0].note.is_empty() && cleared.matches("### 补充").count() == 1);
}

#[test]
fn suggestions_fill_only_what_is_empty_and_submit_is_stamped() {
    let mine = put(SURVEY, Fill::Pick { q: 0, n: 1, label: "最近的对话".into(), on: true });
    let page = put(&mine, Fill::Suggest { page: Some(0) });
    let f = form(&page);
    assert!(!f.pages[0].questions[0].options[0].on && f.pages[0].questions[0].options[1].on);
    assert_eq!(f.pages[0].questions[1].options.iter().filter(|o| o.on).count(), 2);
    assert!(!f.pages[1].questions[0].rows[0].cells[0].unwrap().on);
    assert!(form(&put(&page, Fill::Suggest { page: None })).pages[1].questions[0].rows[0].cells[0].unwrap().on);
    assert_eq!(form(&put(&page, Fill::Submit)).submitted.as_deref(), Some("2026-12-23T17:00+08:00"));
}

#[test]
fn bad_forms_are_sent_back_with_the_question_named() {
    let why = |text: &str| { let (h, b) = split_head(text).unwrap(); check(&yaml(h).unwrap(), b).unwrap_err() };
    assert!(check(&yaml(split_head(SURVEY).unwrap().0).unwrap(), body(SURVEY)).is_ok());
    assert!(why(&TODO.replace("title: 搬家\n", "")).contains("title"));
    assert!(why(&TODO.replace("2027-01-29", "一月底")).contains("due"));
    assert!(why("---\nform: todo\ntitle: 空\n---\n没有事\n").contains("- [ ]"));
    assert!(why(&SURVEY.replace("（单选）", "")).contains("首屏放什么"));
    assert!(why(&SURVEY.replace("### 还想说的（文字）", "### 首屏放什么（文字）")).contains("两次"));
    assert!(why(&SURVEY.replace("- [ ] 最近的对话", "- [ ] 最近的对话（建议）")).contains("只能有一个"));
    assert!(why(&SURVEY.replace("| 提醒 | [ ] |", "| 提醒 | 无 |")).contains("哪些这次做"));
}

#[test]
fn an_agent_rewrite_keeps_what_was_filled() {
    if !crate::project::undo::git_for_tests() { return; }
    let dir = temp_dir("forms-store");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |id: Option<&str>, text: &str| crate::notes::store(&dir, &studio, Edit::Save(id), text, "codex-mcp-client", "gpt-6.3-astra", &local);
    let text = |s: &Saved| std::fs::read_to_string(studio.abs(&s.path).unwrap()).unwrap();
    let first = save(None, TODO).unwrap();
    assert_eq!(first.path, "Notes/搬家.md");
    fill_now(&dir, &studio, &first.path, &Fill::Tick { n: 3, label: "测短信".into(), on: true }).unwrap();
    // 回话丢了又存一次：勾过了也认得回
    let again = save(None, TODO).unwrap();
    assert_eq!((again.id.as_str(), again.log_id), (first.id.as_str(), None));
    // 改稿：多一件、挪了位置，勾过的照旧
    let longer = TODO.replace("- [ ] 测短信", "- [ ] 新的一件\n- [ ] 测短信").replace("title: 搬家", "title: 搬家清单");
    let second = save(Some(&first.id), &longer).unwrap();
    assert_eq!((second.path.as_str(), second.warnings.len()), ("Notes/搬家清单.md", 1));
    assert!(text(&second).contains("- [x] 测短信") && text(&second).contains("- [ ] 新的一件"));
    assert_eq!(form(&text(&second)).done, 2);
    // 填的那一下能撤
    fill_now(&dir, &studio, &second.path, &Fill::Tick { n: 0, label: "**问人事**要不要清税".into(), on: true }).unwrap();
    let last = list(&studio, 10).unwrap().into_iter().find(|r| r.entry.action == "fill").unwrap();
    assert!(log_undo(&dir, &studio, &last.entry.id).unwrap());
    assert_eq!(form(&text(&second)).done, 2);

    let survey = save(None, SURVEY).unwrap();
    for f in [Fill::Suggest { page: None }, Fill::Answer { q: 3, label: "还想说的".into(), text: "慢一点".into() }, Fill::Note { page: 0, label: "布局".into(), text: "好".into() }] {
        fill_now(&dir, &studio, &survey.path, &f).unwrap();
    }
    assert_eq!(save(None, SURVEY).unwrap().id, survey.id);
    let next = save(Some(&survey.id), &SURVEY.replace("先看两题。", "先看三题。")).unwrap();
    let f = form(&text(&next));
    assert!(f.pages[0].questions[0].options[0].on && f.pages[1].questions[1].answer == "慢一点" && f.pages[0].note == "好", "{}", text(&next));

    // 笔记和这两种不能互相改、合并、取代
    let note = "---\nclaim: 一句\nconfidence: 高\n---\n## 结论\n## 依据\n";
    assert!(matches!(save(Some(&first.id), note), Err(EditError::Rejected(_))));
    let plain = save(None, note).unwrap();
    assert!(matches!(save(Some(&plain.id), TODO), Err(EditError::Rejected(_))));
    assert!(matches!(crate::notes::supersede(&dir, &studio, &plain.id, &first.id, crate::notes::Seen::Unasked, "pith", None, &crate::notes::NEVER), Err(EditError::Rejected(_))));
    assert!(matches!(crate::notes::store(&dir, &studio, Edit::Merge { keep: &plain.id, drop: &first.id }, note, "c", "m", &local), Err(EditError::Rejected(_))));
    // 不在 Notes 里的、普通笔记填不了
    assert!(fill_now(&dir, &studio, "Skills/x/SKILL.md", &Fill::Submit).is_err() && fill_now(&dir, &studio, &plain.path, &Fill::Submit).is_err());
}

fn carried(old: &str, new: &str, fresh: bool) -> String {
    let kind = form(old).kind;
    carry(kind, "", body(old), body(new), fresh).unwrap().0
}

#[test]
fn the_same_words_twice_keep_their_own_ticks() {
    let list = "---\nform: todo\ntitle: 账单\n---\n- [ ] 账户 A\n  - [ ] 下载账单\n- [ ] 账户 B\n  - [ ] 下载账单\n- [ ] 收尾\n- [ ] 收尾\n";
    let mine = put(&put(list, Fill::Tick { n: 3, label: "下载账单".into(), on: true }), Fill::Tick { n: 5, label: "收尾".into(), on: true });
    assert_eq!(carried(&mine, list, true), body(&mine));
    // 挪了组、全份只有一处的照样认得
    assert!(carried(&mine, "---\nform: todo\ntitle: 账单\n---\n## 新组\n- [ ] 账户 A\n- [ ] 下载账单\n", true).contains("- [ ] 下载账单"));
    let one = put(TODO, Fill::Tick { n: 3, label: "测短信".into(), on: true });
    assert!(carried(&one, "---\nform: todo\ntitle: 搬家\n---\n## 新组\n- [ ] 测短信\n", true).contains("- [x] 测短信"));
}

#[test]
fn an_older_copy_never_wins_over_what_was_filled_since() {
    let a = put(SURVEY, Fill::Pick { q: 0, n: 0, label: "输入框".into(), on: true });
    let a = put(&a, Fill::Answer { q: 3, label: "还想说的".into(), text: "旧话".into() });
    let b = put(&a, Fill::Pick { q: 0, n: 1, label: "最近的对话".into(), on: true });
    let b = put(&b, Fill::Answer { q: 3, label: "还想说的".into(), text: "".into() });
    assert_eq!(carried(&b, &a, false).trim_end(), body(&b).trim_end());
    // 读的就是最新的：它替站主改的算数
    assert_eq!(carried(&b, &a, true), body(&a));
    let done = put(TODO, Fill::Tick { n: 1, label: "下载证明".into(), on: false });
    assert_eq!(carried(&done, TODO, false), body(&done));
}

#[test]
fn an_unclosed_fence_is_left_alone() {
    let open = SURVEY.replace("说明一句。", "说明一句。\n\n````answer\n原来的\n```").replace("（单选）", "（文字）");
    assert_eq!(filled(&open, &Fill::Answer { q: 0, label: "首屏放什么".into(), text: "新".into() }, "").unwrap_err(), "有一段代码块没关上，请先补好。");
    assert!(filled(&open, &Fill::Note { page: 0, label: "布局".into(), text: "新".into() }, "").is_err());
    let (head, body) = split_head(&open).unwrap();
    assert!(check(&yaml(head).unwrap(), body).unwrap_err().contains("代码块没关上"));
}

#[test]
fn a_page_note_leaves_the_words_around_it() {
    let own = format!("{SURVEY}\n### 补充（文字）\n记录实际情况。\n\n```answer\n周一\n```\n\n见 [[执行记录]]。\n");
    let note = |t: &str, text: &str| put(t, Fill::Note { page: 1, label: "取舍".into(), text: text.into() });
    let new = note(&own, "周二");
    assert_eq!(body(&new), body(&own).replace("周一", "周二"));
    let gone = note(&new, "");
    assert!(gone.contains("记录实际情况。") && gone.contains("[[执行记录]]") && !gone.contains("answer"));
    assert_eq!(form(&note(&gone, "周三")).pages[1].note, "周三");
}

#[test]
fn odd_tables_neither_panic_nor_blow_up() {
    let table = |row: &str| format!("---\nform: survey\ntitle: 表\n---\n### 说明（文字）\n| | 甲 | 乙 |\n| - | - | - |\n{row}\n");
    assert!(carried(&table("| 行 | [x] | [ ] |"), &table("| 行 | [中文] | [ ] |"), true).contains("[中文]"));
    let matrix = |row: &str| table(row).replace("（文字）", "（矩阵）");
    assert!(carried(&matrix("| 行 | [x] | [ ] |"), &matrix("| 行 | [中文] | [ ] |"), true).contains("| [中文] | [ ] |"));
    let wide = format!("---\nform: survey\ntitle: 宽\n---\n### 甲（矩阵）\n{}\n|-|\n{}", "|".repeat(9000), "| [ ] |\n".repeat(9000));
    let (head, body) = split_head(&wide).unwrap();
    assert!(read(&yaml(head).unwrap(), body).unwrap().pages[0].questions[0].rows.is_empty());
}

#[test]
fn limits_hold_after_answers_are_carried() {
    let why = |text: &str| { let (h, b) = split_head(text).unwrap(); check(&yaml(h).unwrap(), b).unwrap_err() };
    assert!(why(&SURVEY.replace("- [ ] 报告（建议）", "- [ ] 导图")).contains("一样"));
    assert!(why(&SURVEY.replace("| 提醒 |", "| 搜 \\| 索 |")).contains("一样"));
    assert!(why(&SURVEY.replace("| 提醒 | [ ] | [ ] |", "| 提醒 | [x] | [x] |")).contains("只能勾一格"));
    if !crate::project::undo::git_for_tests() { return; }
    let dir = temp_dir("forms-limit");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |id: Option<&str>, text: &str| crate::notes::store(&dir, &studio, Edit::Save(id), text, "codex-mcp-client", "gpt-6.3-astra", &local);
    let first = save(None, SURVEY).unwrap();
    fill_now(&dir, &studio, &first.path, &Fill::Suggest { page: None }).unwrap();
    let less = SURVEY.replace("最多 2 个", "最多 1 个").replace("- [ ] 报告（建议）", "- [ ] 报告");
    assert!(matches!(save(Some(&first.id), &less), Err(EditError::Rejected(e)) if e.contains("超过了最多")));
    // 界面上那份不是最新的：不写
    assert_eq!(fill(&dir, &studio, &first.path, "0", &Fill::Submit).unwrap_err(), MOVED);
    // 两份同一个编号：不猜
    std::fs::copy(studio.abs(&first.path).unwrap(), studio.notes().join("复制.md")).unwrap();
    assert!(matches!(save(Some(&first.id), SURVEY), Err(EditError::Rejected(e)) if e.contains("两份")));
    // 没编号的待办不能被并掉
    std::fs::write(studio.notes().join("手写.md"), TODO).unwrap();
    let note = "---\nclaim: 一句\nconfidence: 高\n---\n## 结论\n## 依据\n";
    let plain = save(None, note).unwrap();
    assert!(matches!(crate::notes::store(&dir, &studio, Edit::Merge { keep: &plain.id, drop: "Notes/手写.md" }, note, "c", "m", &local), Err(EditError::Rejected(_))));
}

#[test]
fn bom_line_endings_and_odd_heads_survive() {
    let crlf = format!("\u{feff}{}", SURVEY.replace('\n', "\r\n"));
    let new = put(&crlf, Fill::Answer { q: 3, label: "还想说的".into(), text: "一\n二".into() });
    assert!(new.starts_with("\u{feff}---\r\n") && !new.replace("\r\n", "").contains('\n'), "{new:?}");
    assert_eq!(form(&new).pages[1].questions[1].answer, "一\n二");
    let odd = TODO.replace("title: 搬家\n", "title: 搬家\n\"updated\": 昨天\n");
    assert!(filled(&odd, &Fill::Tick { n: 3, label: "测短信".into(), on: true }, "今天").is_err());
}

/// 同一分钟里站主又改了答案：旧稿带着旧版本的盖不掉，没带版本的不收，带对了才算数
#[test]
fn a_stale_rewrite_in_the_same_minute_never_wins() {
    if !crate::project::undo::git_for_tests() { return; }
    let dir = temp_dir("forms-rev");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = |id: Option<&str>, text: &str, seen: Option<&str>| crate::notes::store_seen(&dir, &studio, Edit::Save(id), text, Seen::Tool { rev: seen, drop: None }, "codex-mcp-client", "gpt-6.3-astra", &local, &crate::notes::NEVER);
    let first = save(None, SURVEY, None).unwrap();
    assert_eq!(first.rev, Some(rev(&std::fs::read_to_string(studio.abs(&first.path).unwrap()).unwrap())));
    let disk = || std::fs::read_to_string(studio.abs(&first.path).unwrap()).unwrap();
    let say = |text: &str| fill_now(&dir, &studio, &first.path, &Fill::Answer { q: 3, label: "还想说的".into(), text: text.into() }).unwrap();
    say("甲");
    let read = disk();
    say("乙");
    // 时间写成一样的：只看分钟分不出先后
    let stamp = |t: &str| yaml(split_head(t).unwrap().0).unwrap()["updated"].as_str().unwrap().to_string();
    std::fs::write(studio.abs(&first.path).unwrap(), disk().replace(&stamp(&disk()), &stamp(&read))).unwrap();
    let draft = read.replace("先看两题。", "先看三题。");
    let before = disk();
    assert!(matches!(save(Some(&first.id), &draft, None), Err(EditError::Conflict(c)) if c.rev == rev(&before)));
    assert_eq!(disk(), before);
    // 留着站主填的那份，他没看到全文：不给新的版本
    assert_eq!(save(Some(&first.id), &draft, Some(&rev(&read))).unwrap().rev, None);
    assert_eq!(form(&disk()).pages[1].questions[1].answer, "乙");
    // 内容已经一样的，没带也认回
    assert_eq!(save(Some(&first.id), &draft, None).unwrap().log_id, None);
    say("丙");
    assert!(matches!(save(Some(&first.id), &draft.replace("三题", "四题"), None), Err(EditError::Conflict(c)) if c.by == "站主"));
    assert_eq!(save(Some(&first.id), &draft, Some(&rev(&disk()))).unwrap().rev, Some(rev(&disk())));
    assert_eq!(form(&disk()).pages[1].questions[1].answer, "甲");
}

/// 记日志用的原因不带题目原文，别的照旧
#[test]
fn logged_reasons_leave_titles_out() {
    let why = |text: &str| { let (h, b) = split_head(text).unwrap(); check(&yaml(h).unwrap(), b).unwrap_err() };
    assert_eq!(untitled(&why(&SURVEY.replace("## 取舍", "## 布局"))), "「…」出现了两次，页名不能重复。");
    assert_eq!(untitled("「选「甲」吗」没写题型，请在题目后面加（单选）。"), "「…」没写题型，请在题目后面加（单选）。");
    assert_eq!(untitled("文件里有两处「反馈」，填的话对不上是哪一处。"), "文件里有两处「…」，填的话对不上是哪一处。");
    for same in ["缺少「结论」和「依据」，请补上对应的中英文小标题。", "title 不能为空，请写一个题目。", "「没写完"] {
        assert_eq!(untitled(same), same);
    }
}

/// 页名重了不收；盘上手写的有两页同名：认得准才搬，认不准就退回
#[test]
fn answers_never_cross_between_pages_with_one_name() {
    let why = |text: &str| { let (h, b) = split_head(text).unwrap(); check(&yaml(h).unwrap(), b).unwrap_err() };
    assert_eq!(why(&SURVEY.replace("## 取舍", "## 布局")), "「布局」出现了两次，页名不能重复。");

    let two = "---\nform: survey\ntitle: 回访\n---\n## 反馈\n### 甲（单选）\n- [ ] 好\n- [ ] 差\n\n## 反馈\n### 乙（单选）\n- [ ] 好\n- [ ] 差\n";
    let note = |t: &str, page, text: &str| put(t, Fill::Note { page, label: "反馈".into(), text: text.into() });
    let first = note(two, 0, "第一页的话");
    let run = |old: &str, new: &str| carry(Kind::Survey, "回访", body(old), body(new), false);
    let notes = |body: &str| survey(&body.lines().collect::<Vec<_>>(), "回访").into_iter().map(|p| p.note).collect::<Vec<_>>();
    // 只第一页填过：哪一页改了名都不串
    let last = two.replacen("## 反馈", "## 反馈一", 1);
    let tail = "## 反馈\n### 乙";
    let next = two.replace(tail, "## 反馈二\n### 乙");
    assert_eq!(notes(&run(&first, &next).unwrap().0), ["第一页的话", ""]);
    assert!(run(&first, &last).unwrap_err().contains("反馈"));
    // 两页都填过：没着落的那句要原样带上才收
    let both = note(&first, 1, "第二页的话");
    assert!(run(&both, &next).unwrap_err().contains("两处「反馈」"));
    let brought = format!("{next}\n### 补充（文字）\n\n```answer\n第二页的话\n```\n");
    assert_eq!(notes(&run(&both, &brought).unwrap().0), ["第一页的话", "第二页的话"]);
    // 两页填的一样：一处只抵一处，第二页的丢了就退回
    let twins = note(&first, 1, "第一页的话");
    assert!(run(&twins, &next).unwrap_err().contains("两处「反馈」"));
    let brought = brought.replace("第二页的话", "第一页的话");
    assert_eq!(notes(&run(&twins, &brought).unwrap().0), ["第一页的话", "第一页的话"]);
    // 没重名的那页改了名、也填着一样的话：它的话不能拿来证明同名的那页没丢
    let three = |b: &str| format!("{b}\n## 总结\n### 丙（单选）\n- [ ] 好\n- [ ] 差\n");
    let mine = put(&three(&twins), Fill::Note { page: 2, label: "总结".into(), text: "第一页的话".into() });
    let last = |b: &str| format!("{}\n### 补充（文字）\n\n```answer\n第一页的话\n```\n", three(b).replace("## 总结", "## 小结"));
    assert!(run(&mine, &last(&next)).unwrap_err().contains("两处「反馈」"));
    assert_eq!(notes(&run(&mine, &last(&brought)).unwrap().0), ["第一页的话"; 3]);
    // 新加的「总结」恰好也填着那句话：题不一样，不能证明第二页的没丢
    let both = note(&first, 1, "无");
    let added = |b: &str| format!("{}\n### 补充（文字）\n\n```answer\n无\n```\n", three(b));
    assert!(run(&both, &added(&next)).unwrap_err().contains("两处「反馈」"));
    let brought = format!("{next}\n### 补充（文字）\n\n```answer\n无\n```\n");
    assert_eq!(notes(&run(&both, &added(&brought)).unwrap().0), ["第一页的话", "无", "无"]);
    // 同名的题照所在的页认
    let same = two.replace(tail, "## 别的\n### 甲");
    let mine = put(&same, Fill::Pick { q: 1, n: 1, label: "差".into(), on: true });
    let moved = run(&mine, &same.replacen("### 甲", "### 丙", 1)).unwrap().0;
    assert!(moved.ends_with("- [ ] 好\n- [x] 差\n") && moved.matches("[x]").count() == 1, "{moved}");
    // 两道同名的题选的一样，也是一处只抵一处
    let mine = put(&mine, Fill::Pick { q: 0, n: 1, label: "差".into(), on: true });
    let renamed = same.replace("## 别的\n### 甲", "## 改了\n### 丁");
    assert!(run(&mine, &renamed).unwrap_err().contains("两处「甲」"));
    // 题也一样：没重名的「戊」改名成「己」，它的「差」不能抵同名的「甲」
    let more = |b: &str, name: &str| format!("{b}\n### {name}（单选）\n- [ ] 好\n- [x] 差\n");
    assert!(run(&more(&mine, "戊"), &more(&renamed, "己")).unwrap_err().contains("两处「甲」"));
    // 别的页上选得一样的、同一页里说明不一样的，也都不能抵
    let split = same.replace("## 别的\n### 甲", "## 别的\n### 丁");
    let other = more(&format!("{split}\n## 新页\n"), "庚");
    assert!(run(&mine, &other).unwrap_err().contains("两处「甲」"));
    let hinted = format!("{split}\n### 庚（单选）\n另一句说明\n\n- [ ] 好\n- [x] 差\n");
    assert!(run(&mine, &hinted).unwrap_err().contains("两处「甲」"));
    // 同一页新加一道一样的文字题、答案也恰好一样：不能证明改了名的那道没丢；先只换名字就收，再加新的也收
    let ask = |name: &str, said: &str| format!("### {name}（文字）\n\n```answer\n{said}\n```\n\n");
    let old = format!("## 一\n{}## 二\n{}", ask("建议", ""), ask("建议", "无"));
    let only = |said: &str| format!("## 一\n{}## 二\n{}", ask("建议", ""), ask("课程建议", said));
    assert!(run(&old, &format!("{}{}", only(""), ask("其他要求", "无"))).unwrap_err().contains("新加的下一次再存"));
    // 几组同名的页一起换名字，没加新的：收
    let four = |pages: [&str; 4], names: [&str; 4]| (0..4).map(|i| format!("## {}\n{}### 补充（文字）\n\n```answer\n话{i}\n```\n\n", pages[i], ask(names[i], ["甲", "乙", "丙", "丁"][i]))).collect::<String>();
    let new = four(["一", "二", "三", "四"], ["子", "丑", "寅", "卯"]);
    assert_eq!(run(&four(["反馈", "反馈", "评价", "评价"], ["建议"; 4]), &new).unwrap().0, new);
    let next = run(&old, &only("无")).unwrap().0;
    let more = format!("{}{}", only("无"), ask("其他要求", ""));
    assert_eq!(run(&next, &more).unwrap().0, more);
}

/// 退回以后照提示改（同名的换名，别的原样带上）就收，也过得了存之前的检查
#[test]
fn renaming_the_twins_as_told_gets_through() {
    let q = |name: &str, hint: &str, on: bool| format!("### {name}（单选）\n{hint}\n\n- [ ] 好\n- [{}] 差\n\n", if on { "x" } else { " " });
    let note = |t: &str| format!("### 补充（文字）\n\n```answer\n{t}\n```\n\n");
    let form = |pages: [&str; 2], names: [&str; 2], hints: [&str; 2], filled: bool| (0..2).map(|i| {
        format!("## {}\n{}{}", pages[i], q(names[i], hints[i], filled), if filled { note(["前", "后"][i]) } else { String::new() })
    }).collect::<String>();
    let run = |old: &str, new: &str| carry(Kind::Survey, "回访", old, new, false).map(|(b, _)| b);
    // 只有页同名、只有题同名、都同名（说明一样和不一样）
    for (pages, names, hints) in [(["反馈"; 2], ["甲", "乙"], [""; 2]), (["一", "二"], ["甲"; 2], [""; 2]), (["反馈"; 2], ["甲"; 2], ["本科生", "研究生"]), (["反馈"; 2], ["甲"; 2], [""; 2])] {
        let old = form(pages, names, hints, true);
        let (p, n) = (if pages[0] == pages[1] { ["反馈一", "反馈二"] } else { pages }, if names[0] == names[1] { ["甲一", "甲二"] } else { names });
        assert!(run(&old, &form(p, n, hints, false)).unwrap_err().contains("两处"), "{pages:?} {names:?}");
        let new = form(p, n, hints, true);
        let kept = run(&old, &new).unwrap();
        assert_eq!(kept, new);
        check(&yaml("form: survey\ntitle: 回访\n").unwrap(), &kept).unwrap();
    }
}

/// 改了答案再交一次：换时间；同一分钟里又点一次什么都不写，也不报错
#[test]
fn a_survey_can_be_submitted_again() {
    let once = put(SURVEY, Fill::Submit);
    assert!(filled(&once, &Fill::Submit, "2026-12-23T17:00+08:00").unwrap().is_none());
    let again = filled(&once, &Fill::Submit, "2026-12-23T18:30+08:00").unwrap().unwrap();
    assert_eq!(form(&again).submitted.as_deref(), Some("2026-12-23T18:30+08:00"));
}

/// 上回写好了、索引没跟上：同一份再交一次补上
#[test]
fn saving_the_same_form_again_repairs_the_index() {
    if !crate::project::undo::git_for_tests() { return; }
    let dir = temp_dir("forms-reindex");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let local = LocalModels::new(Mode::Off, studio.llm());
    let save = || crate::notes::store(&dir, &studio, Edit::Save(None), TODO, "codex-mcp-client", "gpt-6.3-astra", &local).unwrap();
    let first = save();
    let c = crate::studio_index::open(&dir).unwrap();
    let rows = || c.query_row("SELECT count(*) FROM search.studio_files WHERE path = ?1", [&first.path], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(rows(), 1);
    c.execute("DELETE FROM search.studio_files WHERE path = ?1", [&first.path]).unwrap();
    assert_eq!((save().id, rows()), (first.id.clone(), 1));
    // 改了名、索引没跟上：再交一次，旧路径也去掉
    c.execute("UPDATE search.studio_files SET path = 'Notes/旧名.md' WHERE path = ?1", [&first.path]).unwrap();
    save();
    let all: Vec<String> = c.prepare("SELECT path FROM search.studio_files WHERE note = ?1").unwrap().query_map([&first.id], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(all, [first.path]);
}

/// 只加了开头的缩进也是改了：读的是旧版的改稿不盖掉
#[test]
fn an_indent_in_an_answer_is_kept() {
    let q = "---\nform: survey\ntitle: 问\n---\n### 写法（文字）\n\n### 另一题（文字）\n";
    let old = put(q, Fill::Answer { q: 0, label: "写法".into(), text: "code".into() });
    let disk = put(q, Fill::Answer { q: 0, label: "写法".into(), text: "    code".into() });
    let (now, _) = carry(Kind::Survey, "问", body(&disk), body(&old), false).unwrap();
    assert_eq!(now, body(&disk));
}
