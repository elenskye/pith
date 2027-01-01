//! 说明书、Studio 技能和对话预设。

use std::sync::atomic::AtomicBool;

use super::handbook::{self, Handbook};
use super::{run, store};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::presets::{self, DAILY, Slot};
use crate::harness::tools::{Env, TOOLS, Toolbox};
use crate::harness::prompt;
use crate::skills;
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
        assert!(!s.uses.is_empty(), "{} 一站", s.name);
        for u in &s.uses {
            match u.kind.as_str() {
                "tool" => assert!(TOOLS.iter().any(|t| t.name == u.id) || crate::pith_tools::spec(&u.id).is_some() || engine.tools.iter().any(|t| t.name() == u.id), "{} 不是工具", u.id),
                "feature" => assert_eq!(u.id, "engine"),
                k => panic!("不认识 {k}"),
            }
        }
    }
    let at = |id: &str| hb.stations.iter().find(|s| s.id == id).unwrap().uses.iter().map(|u| u.id.clone()).collect::<Vec<_>>();
    assert_eq!(at("find"), ["pith_search", "pith_library_search"]);
    assert!(at("ask").contains(&"ask_user".to_string()) && at("split").contains(&"update_plan".to_string()));

    // 给界面的样子：键名照约定
    let v = serde_json::to_value(&hb).unwrap();
    assert!(v["loop"].is_array());
}

#[test]
fn studio_skills_include_the_seeded_format_workflow() {
    let (_dir, state) = app("hb-skills");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    let hb = book(&state);
    assert!(hb.skills.iter().any(|s| s.name == "pith-format-spec" && s.body.contains("pith_format_spec")));
    let format = hb.skills.iter().find(|s| s.name == "pith-format").unwrap();
    assert!(format.editable && !format.name.contains(':'));
    for tool in ["pith_format_spec", "pith_format_plan", "pith_format_apply"] {
        assert!(format.body.contains(tool));
    }
    assert!(hb.skills.iter().all(|s| !s.name.contains(':')));
    handbook::save_user(&data, &st, "write-skill", "我自己的做法：先列提纲。", None).unwrap();
    // 不能借着改换名字；带 --- 头的整份写
    assert!(handbook::save_user(&data, &st, "write-skill", "---\nname: other\n---\n\n正文", None).unwrap_err().contains("名字不能改"));
    handbook::save_user(&data, &st, "write-skill", "---\nname: write-skill\ndescription: 新的一句话\n---\n\n新正文", None).unwrap();
    let s = crate::skills::user_skills(&skills).into_iter().find(|s| s.name == "write-skill").unwrap();
    assert_eq!((s.description.as_str(), s.body.as_str()), ("新的一句话", "新正文"));
    // 空正文不存（只有头的整份也一样）
    assert_eq!(handbook::save_user(&data, &st, "write-skill", "  \n", None).unwrap_err(), "技能是空的。");
    assert_eq!(handbook::save_user(&data, &st, "write-skill", "---\nname: write-skill\ndescription: x\n---\n", None).unwrap_err(), "技能是空的。");
    // 新建一份：名字照规矩；同名的文件夹已经在了（里面那份读不出名字）不盖
    handbook::save_user(&data, &st, "fresh-one", "新的做法", None).unwrap();
    assert!(crate::skills::user_skills(&skills).iter().any(|s| s.name == "fresh-one" && s.body == "新的做法"));
    let class = skills.clone();
    std::fs::create_dir_all(class.join("odd")).unwrap();
    std::fs::write(class.join("odd/SKILL.md"), "---\nname: someone-else\n---\n\n别人的\n").unwrap();
    assert!(handbook::save_user(&data, &st, "odd", "盖掉", None).unwrap_err().contains("已经有"));
    assert_eq!(std::fs::read_to_string(class.join("odd/SKILL.md")).unwrap(), "---\nname: someone-else\n---\n\n别人的\n");
}

#[test]
fn deleting_the_format_skill_keeps_saved_specs_and_can_be_undone() {
    let (_dir, state) = app("hb-format-skill-delete");
    let studio = state.studio();
    let folder = studio.skills().join("pith-format");
    let specs = folder.join("specs");
    std::fs::create_dir_all(&specs).unwrap();
    std::fs::write(specs.join("示例.json"), "{}").unwrap();
    handbook::save_user(&state.paths.root, &studio, "pith-format", "自己定的排版流程。", None).unwrap();
    handbook::delete_user(&state, "pith-format").unwrap();
    assert!(!folder.join("SKILL.md").exists());
    assert_eq!(std::fs::read_to_string(specs.join("示例.json")).unwrap(), "{}");
    state.with_db(|c| handbook::seed_skills(c, &studio)).unwrap();
    assert!(!folder.join("SKILL.md").exists());
    let row = crate::notes::log::latest_undoable(&studio, "skill").unwrap().unwrap();
    assert!(crate::notes::log_undo(&state.paths.root, &studio, &row.entry.id).unwrap());
    assert!(std::fs::read_to_string(folder.join("SKILL.md")).unwrap().contains("自己定的排版流程。"));
}

#[test]
fn seeded_skills_follow_the_builtin_unless_the_user_changed_them() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, state) = app("hb-seed-upgrade");
    let studio = state.studio();
    let file = |n: &str| studio.skills().join(n).join("SKILL.md");
    let read = |n: &str| std::fs::read_to_string(file(n)).unwrap();
    let seed = || state.with_db(|c| handbook::seed_skills(c, &studio)).unwrap();
    let key = |n: &str| format!("{}|{n}", studio.root.display());
    let sha = |s: &str| zotero_import::util::sha256_hex(s.as_bytes());
    let seeded = || -> Vec<String> { serde_json::from_str(&state.with_db(|c| crate::metadata::setting(c, "skills_seeded")).unwrap().unwrap()).unwrap() };
    // 把某一份的记录换成给定的写法（模拟以前种下的）
    let note = |n: &str, entry: String| {
        let mut all: Vec<String> = seeded().into_iter().filter(|e| !e.starts_with(&key(n))).collect();
        all.push(entry);
        state.with_db(|c| crate::metadata::put_setting(c, "skills_seeded", Some(&serde_json::to_string(&all).unwrap()))).unwrap();
    };
    let maps = include_str!("../pith_tools/skills/pith-maps.md");
    let format = include_str!("../pith_tools/skills/pith-format.md");
    // 新 Studio 种下时记了内容
    assert_eq!(read("pith-maps"), maps);
    assert!(seeded().contains(&format!("{}|{}", key("pith-maps"), sha(maps))));

    // 站主没改过、内置的换了：换新
    let old = "---\nname: pith-maps\n---\n\n旧版\n";
    std::fs::write(file("pith-maps"), old).unwrap();
    note("pith-maps", format!("{}|{}", key("pith-maps"), sha(old)));
    seed();
    assert_eq!(read("pith-maps"), maps);
    assert!(seeded().contains(&format!("{}|{}", key("pith-maps"), sha(maps))));

    // 只换过图标的也跟着换新，图标留着；再启动一次不动
    std::fs::write(file("pith-maps"), "---\nname: pith-maps\nicon: pen\n---\n\n旧版\n").unwrap();
    note("pith-maps", format!("{}|{}", key("pith-maps"), sha(old)));
    seed();
    let kept = read("pith-maps");
    assert!(kept.contains("\nicon: pen\n---"), "{kept}");
    assert_eq!(kept.replacen("icon: pen\n", "", 1), maps);
    assert!(seeded().contains(&format!("{}|{}", key("pith-maps"), sha(maps))));
    seed();
    assert_eq!(read("pith-maps"), kept);

    // 内置的自带图标：种下的那份算没改过，照样跟着换新
    let lab = include_str!("../pith_tools/skills/pith-lab.md");
    assert!(read("pith-lab") == lab && lab.contains("\nicon: "));
    seed();
    assert!(seeded().contains(&format!("{}|{}", key("pith-lab"), sha(&lab.replacen("icon: tube\n", "", 1)))));
    std::fs::write(file("pith-lab"), "---\nname: pith-lab\nicon: tube\n---\n\n旧版\n").unwrap();
    note("pith-lab", format!("{}|{}", key("pith-lab"), sha("---\nname: pith-lab\n---\n\n旧版\n")));
    seed();
    assert_eq!(read("pith-lab"), lab);

    // 站主改过的不动
    note("pith-maps", format!("{}|{}", key("pith-maps"), sha(old)));
    std::fs::write(file("pith-maps"), "---\nname: pith-maps\n---\n\n我自己的\n").unwrap();
    seed();
    assert!(read("pith-maps").contains("我自己的"));

    // 老 Studio：只记了名字，pith-format 是 3.3.0 内置的那份、0444：换新，权限照常
    let v330 = include_str!("../../fixtures/skills/pith-format-3.3.0.md");
    std::fs::write(file("pith-format"), v330).unwrap();
    std::fs::set_permissions(file("pith-format"), std::fs::Permissions::from_mode(0o444)).unwrap();
    note("pith-format", key("pith-format"));
    seed();
    assert_eq!(read("pith-format"), format);
    assert!(!std::fs::metadata(file("pith-format")).unwrap().permissions().readonly());
    assert!(seeded().contains(&format!("{}|{}", key("pith-format"), sha(format))));

    // 老 Studio 里站主改过的（不是哪一版内置的）不动，记录照旧
    note("pith-curate", key("pith-curate"));
    std::fs::write(file("pith-curate"), "---\nname: pith-curate\n---\n\n我的整理法\n").unwrap();
    seed();
    assert!(read("pith-curate").contains("我的整理法"));
    assert!(seeded().contains(&key("pith-curate")));
}

/// 算完升级动作、换新之前外部编辑器存了一下：换之前现读一次，对不上就当站主改过，不盖、记录照旧，下次启动也不动
#[test]
fn an_external_save_between_plan_and_replace_is_kept() {
    let (_dir, state) = app("hb-seed-race");
    let studio = state.studio();
    let file = studio.skills().join("pith-maps").join("SKILL.md");
    let seed = || state.with_db(|c| handbook::seed_skills(c, &studio)).unwrap();
    let key = format!("{}|pith-maps", studio.root.display());
    let sha = |s: &str| zotero_import::util::sha256_hex(s.as_bytes());
    let seeded = || -> Vec<String> { serde_json::from_str(&state.with_db(|c| crate::metadata::setting(c, "skills_seeded")).unwrap().unwrap()).unwrap() };
    let old = "---\nname: pith-maps\n---\n\n旧版\n";
    std::fs::write(&file, old).unwrap();
    let mut all: Vec<String> = seeded().into_iter().filter(|e| !e.starts_with(&key)).collect();
    all.push(format!("{key}|{}", sha(old)));
    state.with_db(|c| crate::metadata::put_setting(c, "skills_seeded", Some(&serde_json::to_string(&all).unwrap()))).unwrap();
    let mine = "---\nname: pith-maps\n---\n\n外部编辑器刚存的\n";
    crate::seeds::BEFORE_WRITE.with(|hook| hook.set(Some(Box::new(move |path: &std::path::Path| std::fs::write(path, mine).unwrap()))));
    seed();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), mine, "没盖掉");
    assert!(seeded().contains(&format!("{key}|{}", sha(old))), "记录照旧");
    assert!(!std::fs::read_dir(file.parent().unwrap()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".tmp")), "临时文件删了");
    seed();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), mine, "下次启动：改过的不动");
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
fn retired_preset_falls_back_without_losing_transcript_text() {
    use serde_json::json;
    let c = crate::db::tests::memory_db();
    let uid = store::create(&c, "旧对话", NOW).unwrap();
    presets::set_slot(&c, Slot::Chat, "terra").unwrap();
    c.execute("UPDATE conversations SET preset = 'step' WHERE uid = ?1", [&uid]).unwrap();
    store::add_message_id(&c, &uid, "you", &json!({"text":"问"}), NOW).unwrap();
    let body = json!({"paragraphs":["界面段落"], "transcript":[{"role":"assistant","parts":[
        {"type":"reasoning","text":"想","opaque":{"origin":{"provider":"stepfun","model":"old"},"data":{}}},
        {"type":"text","text":"回放正文"}
    ]}]});
    store::add_message_id(&c, &uid, "pith", &body, NOW).unwrap();
    presets::on_startup(&c);
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(conv.preset_effective, "terra");
    assert_eq!(super::body::history(&conv)[1].text(), "回放正文");
}

#[test]
fn the_conversation_preset_overrides_the_chat_slot() {
    let (_dir, state) = app("hb-presets");
    let conv = state.with_db(|c| store::create(c, "问", NOW)).unwrap();
    let get = || state.with_db(|c| store::get(c, &conv)).unwrap();
    // 新对话：没换过，跟着默认预设
    assert_eq!((get().preset, get().preset_effective.as_str()), (None, DAILY));
    state.with_db(|c| store::set_preset(c, &conv, Some("qwen"))).unwrap();
    assert_eq!((get().preset.as_deref(), get().preset_effective.as_str()), (Some("qwen"), "qwen"));

    // 改 对话默认预设：没换过的对话跟着变，换过的照旧
    let other = state.with_db(|c| store::create(c, "另一段", NOW)).unwrap();
    state.with_db(|c| presets::set_slot(c, Slot::Chat, "fable").map(|_| ())).unwrap();
    assert_eq!(state.with_db(|c| store::get(c, &other)).unwrap().preset_effective, "fable");
    assert_eq!(get().preset_effective, "qwen");
    // 换回跟着默认预设（null）；换成没有的预设不行
    state.with_db(|c| store::set_preset(c, &conv, None)).unwrap();
    assert_eq!((get().preset, get().preset_effective.as_str()), (None, "fable"));
    assert_eq!(state.with_db(|c| store::set_preset(c, &conv, Some("没有的"))).unwrap_err(), "没有这个预设。");
    // 对话换的预设被删了：跟回默认预设
    state.with_db(|c| store::set_preset(c, &conv, Some("helium"))).unwrap();
    state.with_db(|c| presets::delete_preset(c, "helium").map(|_| ())).unwrap();
    assert_eq!((get().preset.as_deref(), get().preset_effective.as_str()), (Some("helium"), "fable"));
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
    c.execute("INSERT INTO roles (uid, name, mark, line, prompt, model, position, created_at, updated_at) VALUES ('editor', '编辑', '编', '', '', 'ember', 1, ?1, ?1)", [NOW]).unwrap();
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
    let conv = state.with_db(|c| store::create(c, "问", NOW)).unwrap();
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
    state.with_db(|c| {
        presets::set_slot(c, Slot::Member, "ember")?;
        presets::delete_preset(c, "qwen").map(|_| ())
    }).unwrap();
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
    let conv = state.with_db(|c| store::create(c, "问", NOW)).unwrap();
    assert_eq!(state.with_db(|c| store::get(c, &conv)).unwrap().preset_effective, first);
}

#[test]
fn retired_plugin_setting_is_ignored() {
    let (_dir, state) = app("hb-retired-plugins");
    let before = book(&state);
    for value in [r#"["format","web","pdf"]"#, "旧的坏值"] {
        state.with_db(|c| crate::metadata::put_setting(c, "agent.plugins.off", Some(value))).unwrap();
        let toolbox = Toolbox::for_chat(false).with_pith(run::pith_on(&state)).with_perms(&super::perms::load(&state));
        assert!(toolbox.has("pith_web_fetch") && toolbox.specs().iter().any(|s| s.name == "load_tools" && s.description.contains("pith_format_spec：")) && toolbox.has("pdf_read"));
        assert_eq!(book(&state), before);
    }
}

#[test]
fn a_new_skill_of_your_own() {
    let (_dir, state) = app("hb-new-skill");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    let made = handbook::create_user(&data, &st, " Tidy notes ", "# 整理笔记\n\n把这周的笔记按主题分好。\n\n1. 先列主题", None).unwrap();
    assert_eq!(made.name.as_str(), "tidy-notes", "名字照规矩整理");
    // 文件头自动带名字和一句话（和「复制一份」的写法一样）
    let file = skills.join("tidy-notes/SKILL.md");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("---\nname: tidy-notes\ndescription: \"把这周的笔记按主题分好。\"\n---\n\n# 整理笔记"), "{text}");
    // 列得出来：说明书「你的」、/ 单子、对话里 /名字 能用
    let hb = book(&state);
    let card = hb.skills.iter().find(|s| s.name == "tidy-notes").expect("说明书里有");
    assert_eq!((card.editable, card.description.as_str()), (true, "把这周的笔记按主题分好。"));
    assert!(skills::user_skills(&skills).iter().any(|s| s.name == "tidy-notes"));
    let conv = state.with_db(|c| store::create(c, "问", NOW)).unwrap();
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "整理一下", "2026-12-05", Some("/tidy-notes"))).unwrap();
    assert_eq!(body["command"], "tidy-notes");
    assert!(body["sent"].as_str().unwrap().contains("先列主题"));
    // 重名的拒（不盖）；名字不合规矩的拒；空正文拒
    assert!(handbook::create_user(&data, &st, "tidy-notes", "换掉", None).unwrap_err().contains("已经有"));
    assert!(std::fs::read_to_string(&file).unwrap().contains("先列主题"), "没盖掉");
    for bad in ["两个字", "x/y", "-a", "", "project:write-skill"] {
        assert!(handbook::create_user(&data, &st, bad, "正文", None).is_err(), "{bad}");
    }
    assert!(handbook::create_user(&data, &st, "write-skill", "正文", None).is_ok(), "和以前插件里的技能同名也能建");
    assert_eq!(handbook::create_user(&data, &st, "empty-one", " \n ", None).unwrap_err(), "技能是空的。");
    assert!(!skills.join("empty-one/SKILL.md").exists());
}

#[test]
fn skills_left_to_the_user_stay_out_of_the_catalog_but_answer_their_command() {
    let (_dir, state) = app("hb-skill-manual");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    handbook::create_user(&data, &st, "tidy", "# 整理\n\n把笔记按主题分好。", None).unwrap();
    let conv = state.with_db(|c| store::create(c, "问", NOW)).unwrap();
    let catalog = || {
        prompt::system_for("", &Toolbox::for_chat(false), &run::general_skills(&state), None)[0].text.clone()
    };
    assert!(catalog().contains("- tidy："));
    state.with_db(|c| skills::set_auto_in(c, "tidy", false)).unwrap();
    assert!(!catalog().contains("- tidy："));
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "整理", "2026-12-05", Some("/tidy"))).unwrap();
    assert_eq!(body["command"], "tidy");
    assert!(body["sent"].as_str().unwrap().contains("# 整理"));
    assert!(!book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().auto);
    state.with_db(|c| crate::metadata::put_setting(c, skills::MANUAL_KEY, Some(r#"["project:nope","tidy","tidy","a b"]"#))).unwrap();
    assert_eq!(skills::manual(&state), ["tidy"]);
    handbook::delete_user(&state, "tidy").unwrap();
    assert!(skills::manual(&state).is_empty() && !skills.join("tidy").exists());
    let row = crate::notes::log::latest_undoable(&st, "skill").unwrap().unwrap();
    assert_eq!(row.entry.skill_manual, Some(true));
    state.with_db(|c| skills::set_auto_in(c, "other", false)).unwrap();
    let file = skills.join("tidy/SKILL.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "后来存的正文").unwrap();
    assert!(crate::notes::log_undo(&data, &st, &row.entry.id).unwrap_err().contains("后来又改过"));
    assert_eq!(skills::manual(&state), ["other"]);
    std::fs::remove_file(&file).unwrap();
    assert!(crate::notes::log_undo(&data, &st, &row.entry.id).unwrap());
    assert_eq!(skills::manual(&state), ["other", "tidy"]);
    assert!(!book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().auto);
    assert!(std::fs::read_to_string(&file).unwrap().contains("把笔记按主题分好"));
    assert!(!crate::notes::log_undo(&data, &st, &row.entry.id).unwrap());
}

#[test]
fn your_skill_keeps_the_icon_you_pick() {
    let (_dir, state) = app("hb-skill-icon");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    let skills = st.skills();
    handbook::create_user(&data, &st, "tidy", "# 整理\n\n把笔记按主题分好。", None).unwrap();
    assert_eq!(book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().icon, "", "没挑是空的");
    handbook::set_icon(&data, &st, "tidy", "scale").unwrap();
    let file = skills.join("tidy/SKILL.md");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("---\nname: tidy\ndescription: \"把笔记按主题分好。\"\nicon: scale\n---\n\n# 整理"), "{text}");
    assert_eq!(book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().icon, "scale");
    // 换一个：只一行 icon；改正文图标留着；拿掉
    handbook::set_icon(&data, &st, "tidy", "pen").unwrap();
    handbook::save_user(&data, &st, "tidy", "# 整理\n\n新的做法。", None).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.matches("icon:").count(), 1);
    assert!(text.contains("icon: pen") && text.contains("新的做法"), "{text}");
    assert_eq!(skills::user_skills(&skills).iter().find(|s| s.name == "tidy").unwrap().icon, "pen", "/ 单子");
    handbook::set_icon(&data, &st, "tidy", "").unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("icon:"));
    assert!(handbook::set_icon(&data, &st, "tidy", "rocket").unwrap_err().contains("没有"));
    assert!(handbook::set_icon(&data, &st, "nope", "pen").is_err());
    // 没有 --- 头的旧文件：补一个头
    std::fs::create_dir_all(file.parent().unwrap().with_file_name("bare")).unwrap();
    std::fs::write(file.parent().unwrap().with_file_name("bare").join("SKILL.md"), "# 光秃秃\n\n一段。").unwrap();
    handbook::set_icon(&data, &st, "bare", "flag").unwrap();
    let s = skills::user_skills(&skills).into_iter().find(|s| s.name == "bare").unwrap();
    assert_eq!((s.icon.as_str(), s.body.as_str()), ("flag", "# 光秃秃\n\n一段。"));
    // 头没闭合的旧文件：读的时候整份是正文；换图标不丢字，拿掉图标不动文件
    let open = file.parent().unwrap().with_file_name("open");
    std::fs::create_dir_all(&open).unwrap();
    let old = "---\nname: open\n# 忘了收头\n\n一段。";
    std::fs::write(open.join("SKILL.md"), old).unwrap();
    handbook::set_icon(&data, &st, "open", "").unwrap();
    assert_eq!(std::fs::read_to_string(open.join("SKILL.md")).unwrap(), old);
    handbook::set_icon(&data, &st, "open", "pen").unwrap();
    let s = skills::user_skills(&skills).into_iter().find(|s| s.name == "open").unwrap();
    assert_eq!((s.icon.as_str(), s.body.as_str()), ("pen", old));
}

/// 说明书不再列工具清单（3.4.0 第 8 期去掉，开关在「Pith 工具」「引擎工具」两页）
#[test]
fn the_handbook_has_no_tool_list() {
    let (_dir, state) = app("hb-no-tools");
    let v = serde_json::to_value(book(&state)).unwrap();
    assert!(v.get("plugins").is_none() && v.get("tools").is_none() && v["skills"][0].get("icon").is_some() && v["skills"][0].get("auto").is_some());
}

/// 设置页和 Agent 共用日志；两个入口可以交替撤回，冲突时都拒绝。
#[test]
fn skill_saves_and_deletes_can_be_undone() {
    use crate::notes::{log, log_list, log_undo};
    use crate::pith_tools::{call, Client, Ctx, Origin};
    use serde_json::json;
    if !crate::project::undo::git_for_tests() { return; }
    let (_dir, state) = app("hb-skill-undo");
    let data = &state.paths.root;
    let st = state.studio();
    let latest = || log::latest_undoable(&st, "skill").unwrap().unwrap().entry.id;
    let file = st.skills().join("tidy/SKILL.md");
    let read = || std::fs::read_to_string(&file).unwrap();

    // 旧记录不参与撤回；没有 SQL migration。
    let old = data.join("snapshots/studio/rounds.json");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, "[]").unwrap();
    assert!(log::latest_undoable(&st, "skill").unwrap().is_none());

    let made = handbook::create_user(data, &st, "tidy", "第一版。", Some("scale")).unwrap();
    assert_eq!(made.icon, "scale");
    let created = latest();
    let first = read();
    let old_round = log_list(&st, 1).unwrap().pop().unwrap().entry.round.unwrap();
    let legacy = serde_json::to_string(&[old_round]).unwrap();
    std::fs::write(&old, &legacy).unwrap();
    handbook::save_user(data, &st, "tidy", "第二版。", None).unwrap();
    let edited = latest();
    let rows = log_list(&st, 100).unwrap();
    assert_eq!(rows[0].entry.id, edited);
    assert_eq!(rows[0].entry.client, "pith");
    assert_eq!(rows[0].entry.action, "update");
    assert!(log_undo(data, &st, &edited).unwrap(), "数据撤回撤设置页的改动");
    assert_eq!(read(), first);
    assert_eq!(latest(), created);
    assert!(!log_undo(data, &st, &edited).unwrap());

    let ctx = Ctx::outside(&state, Client::new("claude-ai"), Origin::Local);
    call("pith_deck_style", &json!({"action":"prefer", "text":"演示稿偏好", "model":"test"}), &ctx).unwrap();
    let prefs = log_list(&st, 1).unwrap().pop().unwrap();
    assert!(prefs.can_undo && prefs.entry.path.ends_with("偏好.md"));
    assert_eq!(latest(), created, "演示稿偏好不在技能墙撤");

    call("pith_save_skill", &json!({"name":"tidy", "rev":crate::notes::form::rev(&read()), "body":"---\nname: tidy\n---\nAgent 的做法。"}), &ctx).unwrap();
    let agent = latest();
    assert!(read().contains("Agent 的做法"));
    assert!(log_undo(data, &st, &agent).unwrap(), "设置页撤 Agent 的改动");
    assert!(!log_undo(data, &st, &agent).unwrap());
    assert_eq!(read(), first);

    handbook::set_icon(data, &st, "tidy", "pen").unwrap();
    let icon = latest();
    assert!(read().contains("icon: pen"));
    assert!(log_undo(data, &st, &icon).unwrap());
    assert_eq!(read(), first);
    let attached = file.with_file_name("example.bin");
    std::fs::write(&attached, [0xff, 0x00]).unwrap();
    handbook::delete_user(&state, "tidy").unwrap();
    let deleted = latest();
    assert!(!file.exists() && !attached.exists());
    assert_eq!(log_list(&st, 1).unwrap()[0].entry.skill_manual, Some(false));
    assert!(log_undo(data, &st, &deleted).unwrap());
    assert!(book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().auto);
    assert_eq!(read(), first);
    assert_eq!(std::fs::read(&attached).unwrap(), [0xff, 0x00]);

    handbook::save_user(data, &st, "tidy", "第三版。", None).unwrap();
    let third = latest();
    let third_text = read();
    assert!(log_undo(data, &st, &created).unwrap_err().contains("后来又改过"));
    std::fs::write(&file, "外面又改过了。").unwrap();
    assert!(log_undo(data, &st, &third).unwrap_err().contains("后来又改过"));
    assert_eq!(read(), "外面又改过了。");
    assert_eq!(latest(), third);
    let rows = log_list(&st, 100).unwrap();
    for id in [edited, agent, icon, deleted] {
        assert!(rows.iter().any(|r| r.entry.id == id && r.undone && !r.can_undo));
    }
    // 外部把正文恢复到这回的结果后，可依次撤第三版和新建；旧记录不复活。
    std::fs::remove_file(&attached).unwrap();
    std::fs::write(&file, third_text).unwrap();
    assert!(log_undo(data, &st, &third).unwrap());
    assert!(log_undo(data, &st, &created).unwrap());
    assert!(!file.exists());
    assert!(log::latest_undoable(&st, "skill").unwrap().is_none());
    handbook::create_user(data, &st, "tidy", "重新建。", None).unwrap();
    assert!(read().contains("重新建"));
    assert_eq!(std::fs::read_to_string(old).unwrap(), legacy);
    for off in [st.library(), st.sources(), st.root.clone()] {
        assert!(crate::project::undo::before_write(data, &st, &off).is_err());
    }
}

#[test]
fn skill_writes_refuse_an_incomplete_snapshot() {
    if !crate::project::undo::git_for_tests() { return; }
    let (_dir, state) = app("hb-skill-snapshot");
    let data = &state.paths.root;
    let st = state.studio();
    handbook::create_user(data, &st, "tidy", "正文", None).unwrap();
    let file = st.skills().join("tidy/SKILL.md");
    let before = crate::notes::log_list(&st, 100).unwrap().len();
    let target = file.clone();
    crate::project::undo::BEFORE_CAPTURE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || std::fs::write(target, "站主刚存的正文").unwrap()));
    });
    assert!(handbook::save_user(data, &st, "tidy", "Pith 改的正文", None).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "站主刚存的正文");
    assert_eq!(crate::notes::log_list(&st, 100).unwrap().len(), before);

    let ignored = file.with_file_name(".DS_Store");
    std::fs::write(&ignored, "快照不拍").unwrap();
    assert!(handbook::delete_user(&state, "tidy").is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "站主刚存的正文");
    assert_eq!(std::fs::read_to_string(ignored).unwrap(), "快照不拍");
    assert_eq!(crate::notes::log_list(&st, 100).unwrap().len(), before);
}

/// 删除后、拍快照前外部又存了同名文件：路径集合相同也不能记成删除。
#[test]
fn deleting_a_skill_preserves_external_saves_on_rollback() {
    if !crate::project::undo::git_for_tests() { return; }
    let (_dir, state) = app("hb-skill-delete-race");
    let data = &state.paths.root;
    let st = state.studio();
    for (name, changed) in [("same", false), ("different", true)] {
        handbook::create_user(data, &st, name, "旧正文", None).unwrap();
        state.with_db(|c| skills::set_auto_in(c, name, false)).unwrap();
        let file = st.skills().join(name).join("SKILL.md");
        let old = std::fs::read_to_string(&file).unwrap();
        let new = if changed { "站主刚存的正文".to_string() } else { old.clone() };
        let attached = file.with_file_name("example.bin");
        std::fs::write(&attached, [0xff, 0x00]).unwrap();
        let before = crate::notes::log_list(&st, 100).unwrap().len();
        let target = file.clone();
        let next = new.clone();
        crate::project::undo::BEFORE_CAPTURE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                assert!(!target.exists());
                std::fs::write(target, next).unwrap();
            }));
        });
        let err = handbook::delete_user(&state, name).unwrap_err();
        assert!(err.contains("回滚冲突"), "{err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), new);
        let saved = std::fs::read_dir(file.parent().unwrap()).unwrap().filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().starts_with("SKILL.md.rollback-")).unwrap().path();
        assert!(err.contains(&saved.display().to_string()), "{err}");
        assert_eq!(std::fs::read_to_string(saved).unwrap(), old);
        assert_eq!(std::fs::read(attached).unwrap(), [0xff, 0x00]);
        assert!(skills::manual(&state).contains(&name.to_string()));
        assert_eq!(crate::notes::log_list(&st, 100).unwrap().len(), before);
    }
}

/// 撤销删技能：文件先撤，别人占着数据库写锁也不等；放开后「自己用」跟着恢复
#[test]
fn undoing_a_skill_delete_restores_files_without_holding_the_database() {
    if !crate::project::undo::git_for_tests() { return; }
    let (_dir, state) = app("hb-skill-undo-busy");
    let data = state.paths.root.clone();
    let st = state.studio();
    handbook::create_user(&data, &st, "tidy", "正文", None).unwrap();
    state.with_db(|c| skills::set_auto_in(c, "tidy", false)).unwrap();
    let file = st.skills().join("tidy/SKILL.md");
    handbook::delete_user(&state, "tidy").unwrap();
    let id = crate::notes::log::latest_undoable(&st, "skill").unwrap().unwrap().entry.id;
    let other = rusqlite::Connection::open(&state.paths.library_db).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let undoing = std::thread::spawn({
        let (data, st) = (data.clone(), st.clone());
        move || crate::notes::log_undo(&data, &st, &id)
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while !file.exists() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let restored = file.exists();
    other.execute_batch("ROLLBACK").unwrap();
    assert!(undoing.join().unwrap().unwrap());
    assert!(restored, "文件撤销不等数据库的写锁");
    assert_eq!(skills::manual(&state), ["tidy"]);
}

/// 文件撤回来了、设置没存上：这条还能再撤，再撤一次补上设置；期间文件又改过就照旧拒绝
#[test]
fn undoing_a_skill_delete_again_completes_the_setting() {
    if !crate::project::undo::git_for_tests() { return; }
    let (_dir, state) = app("hb-skill-undo-retry");
    let data = &state.paths.root;
    let st = state.studio();
    handbook::create_user(data, &st, "tidy", "正文", None).unwrap();
    state.with_db(|c| skills::set_auto_in(c, "tidy", false)).unwrap();
    let file = st.skills().join("tidy/SKILL.md");
    let attached = file.with_file_name("example.bin");
    std::fs::write(&attached, [0xff, 0x00]).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    handbook::delete_user(&state, "tidy").unwrap();
    let id = crate::notes::log::latest_undoable(&st, "skill").unwrap().unwrap().entry.id;
    let logged = crate::notes::log_list(&st, 100).unwrap().len();
    state.with_db(|c| c.execute_batch("CREATE TRIGGER no_settings BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT, '存不上'); END").map_err(|e| e.to_string())).unwrap();
    let error = crate::notes::log_undo(data, &st, &id).unwrap_err();
    assert!(error.contains("文件已撤回") && error.contains("再撤一次"), "{error}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    assert_eq!(std::fs::read(&attached).unwrap(), [0xff, 0x00]);
    assert!(skills::manual(&state).is_empty());
    assert_eq!(crate::notes::log_list(&st, 100).unwrap().len(), logged, "没撤完不记日志");
    assert_eq!(crate::notes::log::latest_undoable(&st, "skill").unwrap().unwrap().entry.id, id);
    state.with_db(|c| c.execute_batch("DROP TRIGGER no_settings").map_err(|e| e.to_string())).unwrap();

    std::fs::write(&file, "站主刚改的").unwrap();
    assert!(crate::notes::log_undo(data, &st, &id).unwrap_err().contains("后来又改过"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "站主刚改的");
    assert!(skills::manual(&state).is_empty());
    std::fs::write(&file, &text).unwrap();

    assert!(crate::notes::log_undo(data, &st, &id).unwrap());
    assert_eq!(skills::manual(&state), ["tidy"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    assert_eq!(std::fs::read(&attached).unwrap(), [0xff, 0x00]);
    assert!(!crate::notes::log_undo(data, &st, &id).unwrap(), "撤完了不再撤");
}

/// 拍完快照、挪走之前外部改了附属文件：删除失败，改后的内容留在原处
#[test]
fn deleting_a_skill_refuses_files_changed_after_the_snapshot() {
    if !crate::project::undo::git_for_tests() { return; }
    let (_dir, state) = app("hb-skill-delete-attached-race");
    let data = &state.paths.root;
    let st = state.studio();
    handbook::create_user(data, &st, "tidy", "正文", None).unwrap();
    let file = st.skills().join("tidy/SKILL.md");
    let old = std::fs::read_to_string(&file).unwrap();
    let attached = file.with_file_name("example.bin");
    std::fs::write(&attached, [0x01, 0x02]).unwrap();
    let before = crate::notes::log_list(&st, 100).unwrap().len();
    let target = attached.clone();
    crate::notes::AFTER_SNAPSHOT.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || std::fs::write(target, [0xff, 0xfe, 0xfd]).unwrap()));
    });
    assert!(handbook::delete_user(&state, "tidy").is_err());
    assert_eq!(std::fs::read(&attached).unwrap(), [0xff, 0xfe, 0xfd]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), old);
    assert_eq!(crate::notes::log_list(&st, 100).unwrap().len(), before);
    // SKILL.md 本身这时被改了也一样
    let target = file.clone();
    crate::notes::AFTER_SNAPSHOT.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || std::fs::write(target, "外部刚存的").unwrap()));
    });
    assert!(handbook::delete_user(&state, "tidy").is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "外部刚存的");
    assert_eq!(crate::notes::log_list(&st, 100).unwrap().len(), before);
    // 没人动时照常删
    handbook::delete_user(&state, "tidy").unwrap();
    assert!(!file.exists() && !attached.exists());
}

/// Skills 链到 Decks：设置里新建、改、删技能都不往里写，快照拒了也不接着写
#[test]
fn skills_linked_into_decks_are_not_written() {
    let (_dir, state) = app("hb-skills-decks");
    let data = state.paths.root.clone();
    let st = state.paths.studio();
    st.ensure().unwrap();
    let deck = st.decks().join("A");
    std::fs::create_dir_all(&deck).unwrap();
    let _ = std::fs::remove_dir_all(st.skills());
    std::os::unix::fs::symlink(&deck, st.skills()).unwrap();
    assert!(handbook::create_user(&data, &st, "tidy", "正文", None).unwrap_err().contains("Decks"));
    assert!(handbook::save_user(&data, &st, "tidy", "正文", None).is_err());
    assert_eq!(std::fs::read_dir(&deck).unwrap().count(), 0);
}
