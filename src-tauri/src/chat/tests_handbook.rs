//! Agent 说明书和预设的新规则：说明书的数据从清单来、
//! 自带技能改不了、复制的能改、改 对话提示词下一句就生效；
//! 改 对话默认预设只影响没换过的对话；0028 升级。

use std::sync::atomic::AtomicBool;

use super::handbook::{self, Handbook};
use super::{run, store};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::presets::{self, DAILY, Slot};
use crate::harness::tools::{Env, TOOLS, Toolbox};
use crate::harness::{self, prompt};
use crate::plugins;
use crate::paths::DataPaths;

const NOW: &str = "2026-12-05T10:00:00.000Z";

fn app(name: &str) -> (TempDir, AppState) {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    (dir, state)
}

fn book(state: &AppState) -> Handbook {
    handbook::build(state).unwrap()
}

#[test]
fn the_handbook_comes_from_the_real_lists() {
    let (_dir, state) = app("hb-lists");
    let hb = book(&state);
    // 五站：顺序照「问 拆 找 读 留」（交付拿掉了，「写」那站跟着拿掉），靠的都是清单里真有的
    assert_eq!(hb.stations.iter().map(|s| s.name.as_str()).collect::<String>(), "问拆找读留");
    let engine = crate::engines::catalog();
    for s in &hb.stations {
        // 「留」等保存的工具接上再列
        assert_eq!(s.uses.is_empty(), s.id == "keep", "{} 一站", s.name);
        for u in &s.uses {
            match u.kind.as_str() {
                "tool" => assert!(TOOLS.iter().any(|t| t.name == u.id) || engine.tools.iter().any(|t| t.name() == u.id), "{} 不是工具", u.id),
                "feature" => assert_eq!(u.id, "engine"),
                k => panic!("不认识 {k}"),
            }
        }
    }
    let at = |id: &str| hb.stations.iter().find(|s| s.id == id).unwrap().uses.iter().map(|u| u.id.clone()).collect::<Vec<_>>();
    assert_eq!(at("find"), ["kb_search", "library_search"]);
    assert!(at("ask").contains(&"ask_user".to_string()) && at("split").contains(&"update_plan".to_string()));

    // 给界面的样子：键名照约定
    let v = serde_json::to_value(&hb).unwrap();
    assert!(v["loop"].is_array());
}

#[test]
fn builtin_skills_are_read_only_and_a_copy_can_be_edited() {
    let (_dir, state) = app("hb-skills");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    let hb = book(&state);
    let builtin = hb.skills.iter().find(|s| s.origin == "builtin").expect("自带插件有技能").clone();
    assert_eq!((builtin.name.as_str(), builtin.editable, builtin.plugin.as_deref()), ("project:write-skill", false, Some("project")));
    assert!(!builtin.body.is_empty());
    // 自带的改不了
    assert!(handbook::save_user(&data, &st, &builtin.name, "改").unwrap_err().contains("改不了"));
    // 复制一份：成了站主的，名字去掉插件前缀；再复制加后缀
    let copy = handbook::copy_in(&data, &st, &builtin.name).unwrap();
    assert_eq!((copy.name.as_str(), copy.origin.as_str(), copy.editable), ("write-skill", "user", true));
    assert_eq!((copy.description.as_str(), copy.body.as_str()), (builtin.description.as_str(), builtin.body.as_str()));
    assert_eq!(handbook::copy_in(&data, &st, &builtin.name).unwrap().name, "write-skill-2");
    assert!(handbook::copy_in(&data, &st, "没有的").is_err());
    // 复制的能改：一句话照旧，正文换了；对话里用的就是改过的
    handbook::save_user(&data, &st, "write-skill", "我自己的做法：先列提纲。").unwrap();
    let hb = book(&state);
    let mine = hb.skills.iter().find(|s| s.name == "write-skill").unwrap();
    assert_eq!((mine.body.as_str(), mine.description.as_str()), ("我自己的做法：先列提纲。", builtin.description.as_str()));
    // 启动时种进来的 pith-* 不算
    assert_eq!(hb.skills.iter().filter(|s| s.origin == "user" && !s.name.starts_with("pith-")).count(), 2);
    let used = run::skills_for(&skills, None);
    assert!(used.iter().any(|s| s.name == "write-skill" && s.body == "我自己的做法：先列提纲。"));
    // 教外部 Agent 调 pith_* 的（整理脉、导图）对话和技能墙上都先不列；审稿、脚本照列
    for list in [used.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), hb.skills.iter().map(|s| s.name.as_str()).collect()] {
        assert!(!list.contains(&"pith-curate") && !list.contains(&"pith-maps"), "{list:?}");
        assert!(list.contains(&"pith-review") && list.contains(&"pith-scripts"), "{list:?}");
    }
    // 站主自己的技能里提到 pith_ 照列
    handbook::save_user(&data, &st, "my-notes", "先用 `pith_search` 找一遍。").unwrap();
    assert!(run::skills_for(&skills, None).iter().any(|s| s.name == "my-notes"));
    assert!(book(&state).skills.iter().any(|s| s.name == "my-notes"));
    std::fs::remove_dir_all(skills.join("my-notes")).unwrap();
    // 不能借着改换名字；带 --- 头的整份写
    assert!(handbook::save_user(&data, &st, "write-skill", "---\nname: other\n---\n\n正文").unwrap_err().contains("名字不能改"));
    handbook::save_user(&data, &st, "write-skill", "---\nname: write-skill\ndescription: 新的一句话\n---\n\n新正文").unwrap();
    let s = crate::plugins::user_skills(&skills).into_iter().find(|s| s.name == "write-skill").unwrap();
    assert_eq!((s.description.as_str(), s.body.as_str()), ("新的一句话", "新正文"));
    // 空正文不存（只有头的整份也一样）
    assert_eq!(handbook::save_user(&data, &st, "write-skill", "  \n").unwrap_err(), "技能是空的。");
    assert_eq!(handbook::save_user(&data, &st, "write-skill", "---\nname: write-skill\ndescription: x\n---\n").unwrap_err(), "技能是空的。");
    // 新建一份：名字照规矩；同名的文件夹已经在了（里面那份读不出名字）不盖
    handbook::save_user(&data, &st, "fresh-one", "新的做法").unwrap();
    assert!(crate::plugins::user_skills(&skills).iter().any(|s| s.name == "fresh-one" && s.body == "新的做法"));
    let class = skills.clone();
    std::fs::create_dir_all(class.join("odd")).unwrap();
    std::fs::write(class.join("odd/SKILL.md"), "---\nname: someone-else\n---\n\n别人的\n").unwrap();
    assert!(handbook::save_user(&data, &st, "odd", "盖掉").unwrap_err().contains("已经有"));
    assert_eq!(std::fs::read_to_string(class.join("odd/SKILL.md")).unwrap(), "---\nname: someone-else\n---\n\n别人的\n");
}

#[test]
fn project_skills_are_edited_in_their_own_folder_only() {
    let (dir, state) = app("hb-project-skills");
    let root = dir.join("proj");
    std::fs::create_dir_all(root.join(".claude/skills/tidy")).unwrap();
    std::fs::write(root.join(".claude/skills/tidy/SKILL.md"), "---\nname: tidy\ndescription: 整理表格\nallowed-tools: Read\n---\n\n旧的做法\n").unwrap();
    let uid = state
        .with_db(|c| crate::project::store::insert(c, &crate::project::store::New { name: "论文".into(), slug: "thesis".into(), root: root.to_string_lossy().into(), ..Default::default() }, NOW))
        .unwrap();
    let hb = book(&state);
    let s = hb.skills.iter().find(|s| s.origin == "project").unwrap();
    assert_eq!((s.name.as_str(), s.project.as_deref(), s.project_name.as_deref(), s.editable, s.body.as_str()), ("tidy", Some(uid.as_str()), Some("论文"), true, "旧的做法"));
    // 改了写回原处，别的头照旧
    handbook::save_project(&root, "tidy", "新的做法").unwrap();
    let text = std::fs::read_to_string(root.join(".claude/skills/tidy/SKILL.md")).unwrap();
    assert!(text.contains("allowed-tools: Read") && text.ends_with("新的做法\n"), "{text}");
    // 没有的、像密钥的、软链接到外面的：不写
    assert!(handbook::save_project(&root, "nope", "x").is_err());
    let e = handbook::save_project(&root, "tidy", "token: sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").unwrap_err();
    assert!(e.contains("密钥"), "{e}");
    let outside = dir.join("outside");
    std::fs::create_dir_all(outside.join("evil")).unwrap();
    std::fs::write(outside.join("evil/SKILL.md"), "---\nname: evil\ndescription: 外面的\n---\n\n外面\n").unwrap();
    std::os::unix::fs::symlink(&outside, root.join("skills")).unwrap();
    assert!(handbook::save_project(&root, "evil", "改外面的").is_err(), "软链接到主文件夹外面的不认");
    assert_eq!(std::fs::read_to_string(outside.join("evil/SKILL.md")).unwrap(), "---\nname: evil\ndescription: 外面的\n---\n\n外面\n");
}

#[test]
fn a_new_chat_prompt_is_used_from_the_next_turn() {
    let (_dir, state) = app("hb-prompt");
    let system = || state.with_db(|c| Ok(prompt::system_for(&store::chat_prompt(c)?, &Toolbox::for_chat(false), &[], None))).unwrap();
    assert!(system()[1].text.contains("挑剔、追出处"));
    // 设置里就地改：下一回的系统提示就是新的
    state.with_db(|c| store::set_chat_prompt(c, "只用三句话答。").map(|_| ())).unwrap();
    assert!(system()[1].text.ends_with("只用三句话答。"));
}

#[test]
fn the_conversation_preset_overrides_the_chat_slot() {
    let (_dir, state) = app("hb-presets");
    let conv = state.with_db(|c| store::create(c, "问", None, None, NOW)).unwrap();
    let get = || state.with_db(|c| store::get(c, &conv)).unwrap();
    // 新对话：没换过，跟着默认预设
    assert_eq!((get().preset, get().preset_effective.as_str()), (None, DAILY));
    state.with_db(|c| store::set_preset(c, &conv, Some("qwen"))).unwrap();
    assert_eq!((get().preset.as_deref(), get().preset_effective.as_str()), (Some("qwen"), "qwen"));

    // 改 对话默认预设：没换过的对话跟着变，换过的照旧
    let other = state.with_db(|c| store::create(c, "另一段", None, None, NOW)).unwrap();
    state.with_db(|c| presets::set_slot(c, Slot::Chat, "kimi").map(|_| ())).unwrap();
    assert_eq!(state.with_db(|c| store::get(c, &other)).unwrap().preset_effective, "kimi");
    assert_eq!(get().preset_effective, "qwen");
    // 换回跟着默认预设（null）；换成没有的预设不行
    state.with_db(|c| store::set_preset(c, &conv, None)).unwrap();
    assert_eq!((get().preset, get().preset_effective.as_str()), (None, "kimi"));
    assert_eq!(state.with_db(|c| store::set_preset(c, &conv, Some("没有的"))).unwrap_err(), "没有这个预设。");
    // 对话换的预设被删了：跟回默认预设
    state.with_db(|c| store::set_preset(c, &conv, Some("hydrogen"))).unwrap();
    state.with_db(|c| presets::delete_preset(c, "hydrogen").map(|_| ())).unwrap();
    assert_eq!((get().preset.as_deref(), get().preset_effective.as_str()), (Some("hydrogen"), "kimi"));
    // 对话格用着的预设删不了
    assert!(state.with_db(|c| presets::delete_preset(c, "kimi")).is_err());
    // 给界面的样子
    let v = serde_json::to_value(get()).unwrap();
    assert!(v.get("presetEffective").is_some() && v.get("preset").is_some());
}

/// 0028：以前的对话升上来 preset 是 NULL，跟着默认预设（以前别的角色那一行不读）
#[test]
fn conversations_upgraded_to_0028_use_the_default_preset() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    crate::db::configure(&c).unwrap();
    crate::db::upgrade(&mut c, &crate::db::MIGRATIONS[..27], None).unwrap();
    c.execute("INSERT INTO conversations (uid, title, role_uid, kbs, created_at, updated_at) VALUES ('C1', '旧对话', 'editor', '[]', ?1, ?1)", [NOW]).unwrap();
    c.execute("INSERT INTO roles (uid, name, mark, line, prompt, model, position, created_at, updated_at) VALUES ('editor', '编辑', '编', '', '', 'step', 1, ?1, ?1)", [NOW]).unwrap();
    // 升到清库之前那一版（再往上对话清空了）
    let before_reset = crate::db::RESET_VERSION as usize - 1;
    assert_eq!(crate::db::upgrade(&mut c, &crate::db::MIGRATIONS[..before_reset], None).unwrap(), before_reset as i64);
    crate::search::attach_memory(&c).unwrap();
    let v = store::get(&c, "C1").unwrap();
    assert_eq!((v.preset, v.preset_effective), (None, DAILY.to_string()));
    store::set_preset(&c, "C1", Some("qwen")).unwrap();
    assert_eq!(store::get(&c, "C1").unwrap().preset_effective, "qwen");
}

/// 审核第 2、3 条：换成的就是 对话默认预设存 NULL；撤销时原来那个预设删掉了，跟回默认、不报错
#[test]
fn switching_to_the_default_preset_stores_null_and_undo_survives_a_deleted_preset() {
    let (_dir, state) = app("hb-preset-null");
    let conv = state.with_db(|c| store::create(c, "问", None, None, NOW)).unwrap();
    let raw = || state.with_db(|c| store::preset_of(c, &conv)).unwrap();
    state.with_db(|c| store::set_preset(c, &conv, Some("qwen"))).unwrap();
    assert_eq!(raw().as_deref(), Some("qwen"));
    state.with_db(|c| store::set_preset(c, &conv, Some(DAILY))).unwrap();
    assert_eq!(raw(), None, "chat_set_preset 换成 对话默认预设：NULL");
    // chat_preset 工具：换成 对话默认预设，卡上存空的，做了是 NULL；撤销回到原来换过的
    state.with_db(|c| store::set_preset(c, &conv, Some("qwen"))).unwrap();
    let cancel = AtomicBool::new(false);
    let env = super::tests_perms::chat_env(&state, &conv, &cancel);
    let plan = env.change_plan("chat_preset", &serde_json::json!({ "preset": "日常 · Flash Max" })).unwrap();
    assert_eq!(plan.items[0].op["preset"], "");
    assert_eq!(plan.items[0].after.as_deref(), Some("日常 · Flash Max"));
    let done = env.change_apply(&plan, &[]).unwrap();
    assert_eq!(raw(), None);
    super::changes::undo(&state, &done.row.undo).unwrap();
    assert_eq!(raw().as_deref(), Some("qwen"));
    // 再换一次，撤销前把原来的 qwen 删掉：撤销跟回默认（NULL），不报错
    let plan = env.change_plan("chat_preset", &serde_json::json!({ "preset": "英文 · Terra" })).unwrap();
    let done = env.change_apply(&plan, &[]).unwrap();
    assert_eq!(raw().as_deref(), Some("terra"));
    state.with_db(|c| presets::delete_preset(c, "qwen").map(|_| ())).unwrap();
    super::changes::undo(&state, &done.row.undo).unwrap();
    assert_eq!(raw(), None);
}

/// 审核第 4 条：升级前「日常」就被删了的库：对话用第一个认得的预设，就地改提示词存得进去
#[test]
fn without_the_daily_preset_chat_falls_back_to_the_first_one() {
    let (_dir, state) = app("hb-no-daily");
    state
        .with_db(|c| {
            presets::load_in(c)?;
            let rest: Vec<presets::Preset> = presets::recommended_presets().into_iter().filter(|p| p.id != DAILY).collect();
            crate::metadata::put_setting(c, presets::PRESETS_KEY, Some(&serde_json::to_string(&rest).unwrap()))
        })
        .unwrap();
    let first = presets::recommended_presets()[1].id.clone();
    assert_eq!(state.with_db(|c| store::effective_preset(c, None)).unwrap(), first);
    assert_eq!(state.with_db(|c| store::set_chat_prompt(c, "新的")).unwrap(), "新的");
    let conv = state.with_db(|c| store::create(c, "问", None, None, NOW)).unwrap();
    assert_eq!(state.with_db(|c| store::get(c, &conv)).unwrap().preset_effective, first);
}

// ---------- 插件的开关、新建站主的技能 ----------

/// 主对话的工具箱：和 App 里一样照权限、照关掉的插件
fn main_tools(state: &AppState) -> Vec<String> {
    Toolbox::for_chat(false).with_perms(&super::perms::load(state)).without_plugins(&plugins::off(state)).tools().into_iter().map(|t| t.name).collect()
}

#[test]
fn a_plugin_switched_off_is_gone_from_the_toolbox() {
    let (_dir, state) = app("hb-plugin-web");
    let web = |names: &[String]| names.iter().filter(|n| n.starts_with("web_")).cloned().collect::<Vec<_>>();
    assert!(!web(&main_tools(&state)).is_empty());
    state.with_db(|c| plugins::set_in(c, "web", false).map(|_| ())).unwrap();
    assert_eq!(plugins::off(&state), ["web"]);
    assert!(web(&main_tools(&state)).is_empty(), "主对话");
    // 系统提示的插件清单从工具箱出：没有「联网」那一行
    let tb = Toolbox::for_chat(false).without_plugins(&plugins::off(&state));
    let instructions = state.with_db(|c| store::chat_prompt(c)).unwrap();
    assert!(!prompt::system_for(&instructions, &tb, &[], None)[0].text.contains("- 联网："));
    // 说明书：插件卡标着关了
    assert!(!book(&state).plugins.iter().find(|p| p.name == "web").unwrap().enabled);
    // 开回来又有（下一句就照新的）
    state.with_db(|c| plugins::set_in(c, "web", true).map(|_| ())).unwrap();
    assert!(plugins::off(&state).is_empty());
    assert!(!web(&main_tools(&state)).is_empty());
}

#[test]
fn an_engine_group_can_be_switched_off_and_required_ones_cannot() {
    let (_dir, state) = app("hb-plugin-pdf");
    state.with_db(|c| plugins::set_in(c, "pdf", false).map(|_| ())).unwrap();
    let tb = Toolbox::for_chat(true).without_plugins(&plugins::off(&state));
    assert!(tb.tools().iter().all(|t| t.plugin != "pdf" && !t.name.starts_with("pdf_")));
    // 关不了的、不认得的：后端拒
    for name in ["kb", "basic", "project"] {
        assert!(state.with_db(|c| plugins::set_in(c, name, false)).unwrap_err().contains("关不了"), "{name}");
    }
    assert!(state.with_db(|c| plugins::set_in(c, "nope", false)).is_err());
    assert!(state.with_db(|c| plugins::set_in(c, "kb", true)).is_ok(), "开着的再开一次没事");
    // 设置里存了不认识的、关不了的名字：读的时候丢掉，不出错
    state.with_db(|c| crate::metadata::put_setting(c, plugins::OFF_KEY, Some(r#"["nope","kb","pdf","pdf"]"#))).unwrap();
    assert_eq!(plugins::off(&state), ["pdf"]);
    state.with_db(|c| crate::metadata::put_setting(c, plugins::OFF_KEY, Some("不是 JSON"))).unwrap();
    assert!(plugins::off(&state).is_empty());
    // 说明书：插件和 plugins::builtin() 一样多，照真的清单
    state.with_db(|c| plugins::set_in(c, "excel", false).map(|_| ())).unwrap();
    let hb = book(&state);
    assert_eq!(hb.plugins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), plugins::builtin().iter().map(|p| p.name.as_str()).collect::<Vec<_>>());
    for p in &hb.plugins {
        let b = plugins::builtin().iter().find(|b| b.name == p.name).unwrap();
        assert_eq!((p.title.as_str(), p.icon.as_str(), p.required), (b.title.as_str(), b.icon.as_str(), b.required));
        assert_eq!(p.enabled, p.name != "excel", "{}", p.name);
        assert_eq!(p.skills, b.skills.iter().map(|s| s.name.clone()).collect::<Vec<_>>());
        assert!(p.tools.iter().all(|t| t.plugin == p.name));
        for t in &b.tools {
            assert!(p.tools.iter().any(|x| &x.name == t), "{} 少了 {t}", p.name);
        }
    }
    let project = hb.plugins.iter().find(|p| p.name == "project").unwrap();
    assert_eq!(project.skills, ["project:write-skill"]);
    let v = serde_json::to_value(&hb).unwrap();
    assert!(v["plugins"][0].get("required").is_some() && v["plugins"][0].get("enabled").is_some());
}

#[test]
fn the_simulated_model_skips_a_tool_that_is_off() {
    let (_dir, state) = app("hb-plugin-brain");
    let conv = state.with_db(|c| store::create(c, "问", None, None, NOW)).unwrap();
    state.with_db(|c| plugins::set_in(c, "web", false).map(|_| ())).unwrap();
    let cancel = AtomicBool::new(false);
    let env = super::tests_perms::chat_env(&state, &conv, &cancel);
    let tb = Toolbox::for_chat(false).without_plugins(&plugins::off(&state));
    let (o, _) = super::tests_perms::go(&env, &tb, harness::brain::brain(), "https://stats.example.gov/2024 这一页说了什么");
    assert!(!o.text.is_empty() && super::tests_perms::results(&o).iter().all(|r| !r.contains("没有叫")), "{:?}", super::tests_perms::results(&o));
}

#[test]
fn a_new_skill_of_your_own() {
    let (_dir, state) = app("hb-new-skill");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    let made = handbook::create_user(&data, &st, " Tidy notes ", "# 整理笔记\n\n把这周的笔记按主题分好。\n\n1. 先列主题").unwrap();
    assert_eq!((made.name.as_str(), made.origin.as_str()), ("tidy-notes", "user"), "名字照规矩整理");
    // 文件头自动带名字和一句话（和「复制一份」的写法一样）
    let file = skills.join("tidy-notes/SKILL.md");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("---\nname: tidy-notes\ndescription: \"把这周的笔记按主题分好。\"\n---\n\n# 整理笔记"), "{text}");
    // 列得出来：说明书「你的」、/ 单子、对话里 /名字 能用
    let hb = book(&state);
    let card = hb.skills.iter().find(|s| s.name == "tidy-notes").expect("说明书里有");
    assert_eq!((card.origin.as_str(), card.editable, card.description.as_str()), ("user", true, "把这周的笔记按主题分好。"));
    assert!(run::skills_on(&skills, None, &[]).iter().any(|s| s.name == "tidy-notes"));
    let conv = state.with_db(|c| store::create(c, "问", None, None, NOW)).unwrap();
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "整理一下", "2026-12-05", Some("/tidy-notes"))).unwrap();
    assert_eq!(body["command"], "tidy-notes");
    assert!(body["sent"].as_str().unwrap().contains("先列主题"));
    // 重名的拒（不盖）；名字不合规矩的拒；空正文拒
    assert!(handbook::create_user(&data, &st, "tidy-notes", "换掉").unwrap_err().contains("已经有"));
    assert!(std::fs::read_to_string(&file).unwrap().contains("先列主题"), "没盖掉");
    for bad in ["两个字", "x/y", "-a", "", "project:write-skill"] {
        assert!(handbook::create_user(&data, &st, bad, "正文").is_err(), "{bad}");
    }
    assert!(handbook::create_user(&data, &st, "write-skill", "正文").is_ok(), "和自带的同名（去掉插件前缀）能建");
    assert_eq!(handbook::create_user(&data, &st, "empty-one", " \n ").unwrap_err(), "技能是空的。");
    assert!(!skills.join("empty-one/SKILL.md").exists());
}

#[test]
fn skills_left_to_the_user_stay_out_of_the_catalog_but_answer_their_command() {
    let (_dir, state) = app("hb-skill-manual");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    handbook::create_user(&data, &st, "tidy", "# 整理\n\n把笔记按主题分好。").unwrap();
    let conv = state.with_db(|c| store::create(c, "问", None, None, NOW)).unwrap();
    // 名录：和 App 里一样（chat::run 组系统提示）从能用的技能里去掉「自己决定用」关掉的
    let catalog = |state: &AppState| {
        let general: Vec<plugins::Skill> = run::skills_on(&skills, None, &plugins::off(state)).into_iter().filter(|s| s.origin != "project").collect();
        let listed = plugins::listed(&general, &plugins::manual(state));
        prompt::system_for(&state.with_db(|c| store::chat_prompt(c)).unwrap(), &Toolbox::for_chat(false), &listed, None)[0].text.clone()
    };
    let text = catalog(&state);
    assert!(text.contains("- project:write-skill：") && text.contains("- tidy："), "默认开着");
    let hb = book(&state);
    assert!(hb.plugins.iter().all(|p| p.auto) && hb.skills.iter().all(|s| s.auto));

    // 关掉「项目」的：名录里没有，/project:write-skill 照常读进来，工具照旧
    let before = main_tools(&state);
    let hb = state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin("project"), false)).unwrap();
    assert_eq!(hb, ["project:write-skill"]);
    assert_eq!(plugins::manual(&state), ["project:write-skill"]);
    let text = catalog(&state);
    assert!(!text.contains("project:write-skill") && text.contains("- tidy："), "{text}");
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "写一个", "2026-12-05", Some("/project:write-skill"))).unwrap();
    assert_eq!(body["command"], "project:write-skill");
    assert!(body["sent"].as_str().unwrap().contains("# 写项目技能"), "全文读进来了");
    let cancel = AtomicBool::new(false);
    let mut env = super::tests_perms::chat_env(&state, &conv, &cancel);
    env.skills = run::skills_on(&skills, None, &[]);
    assert!(env.skill("project:write-skill").is_ok(), "load_skill 照常");
    assert_eq!(main_tools(&state), before, "工具不受影响");
    let hb = book(&state);
    assert!(!hb.plugins.iter().find(|p| p.name == "project").unwrap().auto && hb.plugins.iter().find(|p| p.name == "basic").unwrap().auto);
    assert!(!hb.skills.iter().find(|s| s.name == "project:write-skill").unwrap().auto);

    // 站主的技能一条一个；/名字 照常
    state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Skill("tidy"), false)).unwrap();
    assert!(!catalog(&state).contains("- tidy："));
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "整理", "2026-12-05", Some("/tidy"))).unwrap();
    assert_eq!(body["command"], "tidy");
    assert!(!book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().auto);

    // 只有工具的插件、不认得的：拒；存了不认得的读的时候丢掉
    assert!(state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin("web"), false)).unwrap_err().contains("没有技能"));
    assert!(state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin("nope"), false)).is_err());
    assert!(state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Skill("project:write-skill"), false)).is_err(), "自带的跟着插件");
    state.with_db(|c| crate::metadata::put_setting(c, plugins::MANUAL_KEY, Some(r#"["project:nope","tidy","tidy","a b"]"#))).unwrap();
    assert_eq!(plugins::manual(&state), ["tidy"]);

    // 删掉的技能：开关一起拿掉；开回来名录又有
    handbook::delete_user(&state, "tidy").unwrap();
    assert!(plugins::manual(&state).is_empty() && !plugins::user_skills(&skills).iter().any(|s| s.name == "tidy"));
    assert!(!skills.join("tidy").exists());
    assert!(handbook::delete_user(&state, "tidy").is_err());
    state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin("project"), true)).unwrap();
    assert!(catalog(&state).contains("- project:write-skill："));
}

#[test]
fn your_skill_keeps_the_icon_you_pick() {
    let (_dir, state) = app("hb-skill-icon");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    handbook::create_user(&data, &st, "tidy", "# 整理\n\n把笔记按主题分好。").unwrap();
    assert_eq!(book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().icon, "", "没挑是空的");
    handbook::set_icon(&data, &st, "tidy", "scale").unwrap();
    let file = skills.join("tidy/SKILL.md");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("---\nname: tidy\ndescription: \"把笔记按主题分好。\"\nicon: scale\n---\n\n# 整理"), "{text}");
    assert_eq!(book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().icon, "scale");
    // 换一个：只一行 icon；改正文图标留着；拿掉
    handbook::set_icon(&data, &st, "tidy", "pen").unwrap();
    handbook::save_user(&data, &st, "tidy", "# 整理\n\n新的做法。").unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.matches("icon:").count(), 1);
    assert!(text.contains("icon: pen") && text.contains("新的做法"), "{text}");
    assert_eq!(run::skills_on(&skills, None, &[]).iter().find(|s| s.name == "tidy").unwrap().icon, "pen", "/ 单子");
    handbook::set_icon(&data, &st, "tidy", "").unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("icon:"));
    assert!(handbook::set_icon(&data, &st, "tidy", "rocket").unwrap_err().contains("没有"));
    assert!(handbook::set_icon(&data, &st, "nope", "pen").is_err());
    // 没有 --- 头的旧文件：补一个头
    std::fs::create_dir_all(file.parent().unwrap().with_file_name("bare")).unwrap();
    std::fs::write(file.parent().unwrap().with_file_name("bare").join("SKILL.md"), "# 光秃秃\n\n一段。").unwrap();
    handbook::set_icon(&data, &st, "bare", "flag").unwrap();
    let s = plugins::user_skills(&skills).into_iter().find(|s| s.name == "bare").unwrap();
    assert_eq!((s.icon.as_str(), s.body.as_str()), ("flag", "# 光秃秃\n\n一段。"));
    // 头没闭合的旧文件：读的时候整份是正文；换图标不丢字，拿掉图标不动文件
    let open = file.parent().unwrap().with_file_name("open");
    std::fs::create_dir_all(&open).unwrap();
    let old = "---\nname: open\n# 忘了收头\n\n一段。";
    std::fs::write(open.join("SKILL.md"), old).unwrap();
    handbook::set_icon(&data, &st, "open", "").unwrap();
    assert_eq!(std::fs::read_to_string(open.join("SKILL.md")).unwrap(), old);
    handbook::set_icon(&data, &st, "open", "pen").unwrap();
    let s = plugins::user_skills(&skills).into_iter().find(|s| s.name == "open").unwrap();
    assert_eq!((s.icon.as_str(), s.body.as_str()), ("pen", old));
}

#[test]
fn plugin_cards_carry_tool_effects() {
    let (_dir, state) = app("hb-plugin-effects");
    let hb = book(&state);
    let effect = |name: &str| hb.plugins.iter().flat_map(|p| &p.tools).find(|t| t.name == name).map(|t| t.effect).unwrap();
    assert_eq!((effect("kb_search"), effect("library_update")), ("read", "write"));
    let v = serde_json::to_value(&hb).unwrap();
    assert!(v["plugins"][0]["tools"][0]["effect"].is_string() && v["skills"][0].get("icon").is_some() && v["skills"][0].get("auto").is_some());
}

/// Studio 的 Skills/：存、删技能之前拍快照，能撤销（3.0.0）；放原件的、Chats/Pith/ 不拍
#[test]
fn skill_saves_and_deletes_can_be_undone() {
    use crate::project::undo::{self, Undone};
    if !crate::project::undo::available() {
        return;
    }
    let (_dir, state) = app("hb-skill-undo");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    handbook::create_user(&data, &st, "tidy", "# 整理\n\n第一版。").unwrap();
    handbook::save_user(&data, &st, "tidy", "# 整理\n\n第二版。").unwrap();
    let file = skills.join("tidy/SKILL.md");
    // 撤销改的那一回：回到第一版
    assert_eq!(undo::undo_last(&data, &skills, false).unwrap(), Undone::Done(1));
    assert!(std::fs::read_to_string(&file).unwrap().contains("第一版"));
    // 删了再撤销：回来了
    handbook::delete_user(&state, "tidy").unwrap();
    assert!(!file.exists());
    assert_eq!(undo::undo_last(&data, &skills, false).unwrap(), Undone::Done(1));
    assert!(std::fs::read_to_string(&file).unwrap().contains("第一版"));
    // 撤销新建的那一回：文件挪进数据目录里的 trash，不进废纸篓
    assert_eq!(undo::undo_last(&data, &skills, false).unwrap(), Undone::Done(1));
    assert!(!file.exists());
    assert!(undo::undo_last(&data, &skills, false).is_err(), "没有能撤销的了");
    // 不拍的地方
    for off in [st.library(), st.sources(), st.root.clone()] {
        assert!(undo::before_write(&data, &st, &off).is_err(), "{}", off.display());
    }
}
