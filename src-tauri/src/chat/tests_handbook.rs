//! Agent 说明书和预设的新规则（2.0.0 第 15 期，`decisions/0061` 第 15 期，站主 12-05 定）：说明书的数据从清单来、
//! 自带技能改不了、复制的能改、改角色提示词下一句就生效；对话换的预设只管主角色、`@` 和 `ask_role` 用自己的、子代理用格子、
//! 改角色的预设只影响没换过的对话、新对话从角色起步、主角色第一句以后不变；0028 升级。

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use super::handbook::{self, Handbook};
use super::{run, store};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::catalog;
use crate::gateway::mock::MockModel;
use crate::gateway::presets::{self, DAILY, Slot};
use crate::harness::crew::Crewed;
use crate::harness::perms::Level;
use crate::harness::tools::{Env, TOOLS, Toolbox};
use crate::harness::{self, prompt};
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

fn role(name: &str, preset: &str) -> store::Role {
    store::Role { uid: String::new(), name: name.into(), mark: String::new(), line: String::new(), prompt: format!("你是{name}。"), model: preset.into(), avatar: String::new(), builtin: false, edited: false }
}

#[test]
fn the_handbook_comes_from_the_real_lists() {
    let (_dir, state) = app("hb-lists");
    let hb = book(&state);
    // 子代理五种：工具、提示词就是 crew.rs、prompt.rs 里真用的那一份
    assert_eq!(hb.crew.iter().map(|c| c.kind.as_str()).collect::<Vec<_>>(), ["find", "search", "read", "review", "work"]);
    for (card, kind) in hb.crew.iter().zip([Crewed::Find, Crewed::Search, Crewed::Read, Crewed::Review, Crewed::Work(Vec::new())]) {
        let tb = kind.toolbox(false);
        let want: Vec<(String, String)> = tb.tools().into_iter().map(|t| (t.name, t.plugin)).collect();
        let got: Vec<(String, String)> = card.tools.iter().map(|t| (t.name.clone(), t.plugin.clone())).collect();
        assert_eq!(got, want, "{} 的工具", card.kind);
        let prompt = prompt::crew_system(kind.key(), &tb, None, false).into_iter().map(|b| b.text).collect::<Vec<_>>().join("\n\n");
        assert_eq!(card.prompt, prompt, "{} 的提示词", card.kind);
    }
    let find = &hb.crew[0];
    assert_eq!((find.slot.as_str(), find.slot_key, find.preset.as_str()), ("查和搜", Slot::Find, presets::EMBER));
    assert_eq!(hb.crew[3].preset, presets::TERRA, "「审」那一格");
    // 「查」只有知识库、文献库的读工具
    assert!(find.tools.iter().all(|t| crate::harness::tools::FIND_TOOLS.contains(&t.name.as_str())));

    // 加一个角色：说明书里自己出现，预设、提示词照存的
    let mine = state.with_db(|c| store::role_save(c, &role("导师", "step"), NOW)).unwrap();
    let hb = book(&state);
    let r = hb.roles.iter().find(|r| r.uid == mine.uid).expect("新建的角色在说明书里");
    assert_eq!((r.preset.as_str(), r.preset_label.as_str(), r.prompt.as_str(), r.builtin), ("step", "长文阅读 · Step-5", "你是导师。", false));
    assert_eq!(hb.roles.len(), 6);
    let picky = &hb.roles[0];
    assert_eq!((picky.uid.as_str(), picky.preset.as_str(), picky.avatar.as_deref()), ("pith", DAILY, Some("picky")), "内置角色没设预设：「日常」");
    // 角色能用的工具 = 主对话的工具箱（照权限）：设成 Never 的就不在
    let all: Vec<String> = Toolbox::for_chat(false).tools().into_iter().map(|t| t.name).collect();
    assert_eq!(picky.tools, all);
    // 「编码」角色在项目里用：给项目里的那份（有项目工具、没有 project_init）
    let coding = hb.roles.iter().find(|r| r.uid == "coding").unwrap();
    let in_project: Vec<String> = Toolbox::for_chat(true).tools().into_iter().map(|t| t.name).collect();
    assert_eq!(coding.tools, in_project);
    assert!(coding.tools.iter().any(|t| t == "read_file") && !coding.tools.iter().any(|t| t == "project_init"));
    assert!(!picky.tools.iter().any(|t| t == "read_file"));
    state.with_db(|c| super::perms::set_in(c, "library_tag", Level::Never).map(|_| ())).unwrap();
    let hb = book(&state);
    assert!(!hb.roles[0].tools.iter().any(|t| t == "library_tag") && all.iter().any(|t| t == "library_tag"));

    // 七站：顺序照「问 拆 找 读 审 写 留」，靠的都是清单里真有的
    assert_eq!(hb.stations.iter().map(|s| s.name.as_str()).collect::<String>(), "问拆找读审写留");
    let engine = crate::engines::catalog();
    for s in &hb.stations {
        assert!(!s.uses.is_empty(), "{} 一站什么都不靠", s.name);
        for u in &s.uses {
            match u.kind.as_str() {
                "tool" => assert!(TOOLS.iter().any(|t| t.name == u.id) || engine.tools.iter().any(|t| t.name() == u.id), "{} 不是工具", u.id),
                "crew" => assert!(hb.crew.iter().any(|c| c.kind == u.id), "{} 不是子代理", u.id),
                "role" => assert!(hb.roles.iter().any(|r| r.uid == u.id), "{} 不是角色", u.id),
                "feature" => assert!(["kb", "engine"].contains(&u.id.as_str())),
                k => panic!("不认识 {k}"),
            }
        }
    }
    let at = |id: &str| hb.stations.iter().find(|s| s.id == id).unwrap().uses.iter().map(|u| u.id.clone()).collect::<Vec<_>>();
    assert_eq!(at("find"), ["find", "search"]);
    assert_eq!(at("review"), ["review", "source_rank"]);
    assert!(at("ask").contains(&"ask_user".to_string()) && at("split").contains(&"update_plan".to_string()));

    // 提示词库：登记的都在，能改
    let p = state.with_db(|c| crate::prompts::save(c, "审稿", "挑三个最大的问题", NOW)).unwrap();
    let hb = book(&state);
    assert_eq!(hb.prompts.iter().map(|x| (x.id.clone(), x.label.clone(), x.editable)).collect::<Vec<_>>(), [(p.uid, "审稿".to_string(), true)]);
    // 给界面的样子：键名照约定
    let v = serde_json::to_value(&hb).unwrap();
    assert!(v["loop"].is_array() && v["roles"][0]["presetLabel"].is_string() && v["crew"][0]["presetLabel"].is_string());
}

#[test]
fn builtin_skills_are_read_only_and_a_copy_can_be_edited() {
    let (_dir, state) = app("hb-skills");
    let data = state.paths.root.clone();
    let hb = book(&state);
    let builtin = hb.skills.iter().find(|s| s.origin == "builtin").expect("自带插件有技能").clone();
    assert_eq!((builtin.name.as_str(), builtin.editable, builtin.plugin.as_deref()), ("project:write-skill", false, Some("project")));
    assert!(!builtin.body.is_empty());
    // 自带的改不了
    assert!(handbook::save_user(&data, &builtin.name, "改").unwrap_err().contains("改不了"));
    // 复制一份：成了站主的，名字去掉插件前缀；再复制加后缀
    let copy = handbook::copy_in(&data, &builtin.name).unwrap();
    assert_eq!((copy.name.as_str(), copy.origin.as_str(), copy.editable), ("write-skill", "user", true));
    assert_eq!((copy.description.as_str(), copy.body.as_str()), (builtin.description.as_str(), builtin.body.as_str()));
    assert_eq!(handbook::copy_in(&data, &builtin.name).unwrap().name, "write-skill-2");
    assert!(handbook::copy_in(&data, "没有的").is_err());
    // 复制的能改：一句话照旧，正文换了；对话里用的就是改过的
    handbook::save_user(&data, "write-skill", "我自己的做法：先列提纲。").unwrap();
    let hb = book(&state);
    let mine = hb.skills.iter().find(|s| s.name == "write-skill").unwrap();
    assert_eq!((mine.body.as_str(), mine.description.as_str()), ("我自己的做法：先列提纲。", builtin.description.as_str()));
    assert_eq!(hb.skills.iter().filter(|s| s.origin == "user").count(), 2);
    let used = run::skills_for(&data, None);
    assert!(used.iter().any(|s| s.name == "write-skill" && s.body == "我自己的做法：先列提纲。"));
    // 不能借着改换名字；带 --- 头的整份写
    assert!(handbook::save_user(&data, "write-skill", "---\nname: other\n---\n\n正文").unwrap_err().contains("名字不能改"));
    handbook::save_user(&data, "write-skill", "---\nname: write-skill\ndescription: 新的一句话\n---\n\n新正文").unwrap();
    let s = crate::plugins::user_skills(&data).into_iter().find(|s| s.name == "write-skill").unwrap();
    assert_eq!((s.description.as_str(), s.body.as_str()), ("新的一句话", "新正文"));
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
fn a_new_role_prompt_is_used_from_the_next_turn() {
    let (_dir, state) = app("hb-prompt");
    let conv = state.with_db(|c| store::create(c, "问", "pith", &[], None, None, NOW)).unwrap();
    let system = || {
        state
            .with_db(|c| {
                let v = store::get(c, &conv)?;
                Ok(prompt::system_for(&store::main_role(c, &v.role)?, &Toolbox::for_chat(false), &[], None))
            })
            .unwrap()
    };
    assert!(system()[1].text.contains("挑剔、追出处"));
    // 说明书里就地改（同一个 role_save）：下一回的系统提示就是新的
    state.with_db(|c| store::role_save(c, &store::Role { prompt: "只用三句话答。".into(), ..store::role_get(c, "pith")? }, NOW).map(|_| ())).unwrap();
    assert!(system()[1].text.ends_with("只用三句话答。"));
    assert_eq!(book(&state).roles[0].prompt, "只用三句话答。");
}

#[test]
fn the_conversation_preset_only_moves_the_main_role() {
    let (_dir, state) = app("hb-presets");
    let setup = state.with_db(|c| presets::load_in(c)).unwrap();
    let conv = state.with_db(|c| store::create(c, "问", "pith", &[], None, None, NOW)).unwrap();
    let get = || state.with_db(|c| store::get(c, &conv)).unwrap();
    // 新对话：没换过，跟着角色
    assert_eq!((get().preset, get().preset_effective.as_str()), (None, DAILY));
    let speaking = |author: &str| state.with_db(|c| Ok(run::speaker_preset(&presets::load_in(c)?, &store::get(c, &conv)?, &run::speaker(c, &store::get(c, &conv)?, author)?))).unwrap();
    state.with_db(|c| store::role_save(c, &store::Role { model: "neon".into(), ..store::role_get(c, "editor")? }, NOW).map(|_| ())).unwrap();
    // 换这段对话的：只管主角色
    state.with_db(|c| store::set_preset(c, &conv, Some("qwen"))).unwrap();
    assert_eq!((get().preset.as_deref(), get().preset_effective.as_str()), (Some("qwen"), "qwen"));
    assert_eq!(speaking("pith"), "qwen");
    assert_eq!(speaking(""), "qwen", "没点名的是主角色");
    assert_eq!(speaking("editor"), "neon", "@ 点名的用它自己角色的");
    assert_eq!(speaking("reviewer"), DAILY, "@ 点名的没设过：「日常」，不看对话换的");
    // 子代理用格子，不跟主角色
    let pk = setup.picks(Some(&speaking("pith")), |_| true);
    assert_eq!((pk.main.model.api_model, pk.sub.model.api_model, pk.find.model.api_model, pk.review.model.api_model), ("qwen4-max", "muse-ember-1.0", "muse-ember-1.0", "gpt-6.1-terra"));
    // ask_role 请来的：用它自己角色的预设
    let cancel = AtomicBool::new(false);
    let asked: Mutex<Vec<String>> = Mutex::default();
    let mut env = super::tests_perms::chat_env(&state, &conv, &cancel);
    let spec = catalog::model("anthropic/claude-haiku-5-5").unwrap();
    env.make_guest = Some(Box::new(|p: &str| {
        asked.lock().unwrap().push(p.to_string());
        Ok((Box::new(MockModel::with_brain(spec, harness::brain::brain())) as Box<dyn crate::gateway::Model>, None))
    }));
    assert_eq!(env.guest("编辑").unwrap().role.uid, "editor");
    assert_eq!(env.guest("审稿人").unwrap().role.uid, "reviewer");
    assert_eq!(asked.lock().unwrap().as_slice(), ["neon", DAILY]);
    drop(env);

    // 改角色的预设：没换过的对话跟着变，换过的照旧
    let other = state.with_db(|c| store::create(c, "另一段", "pith", &[], None, None, NOW)).unwrap();
    state.with_db(|c| store::role_save(c, &store::Role { model: "kimi".into(), ..store::role_get(c, "pith")? }, NOW).map(|_| ())).unwrap();
    assert_eq!(state.with_db(|c| store::get(c, &other)).unwrap().preset_effective, "kimi");
    assert_eq!(get().preset_effective, "qwen");
    // 换回跟着角色（null）；换成没有的预设不行
    state.with_db(|c| store::set_preset(c, &conv, None)).unwrap();
    assert_eq!((get().preset, get().preset_effective.as_str()), (None, "kimi"));
    assert_eq!(state.with_db(|c| store::set_preset(c, &conv, Some("没有的"))).unwrap_err(), "没有这个预设。");
    // 对话换的预设被删了：跟回角色的
    state.with_db(|c| store::set_preset(c, &conv, Some("hydrogen"))).unwrap();
    state.with_db(|c| presets::delete_preset(c, "hydrogen").map(|_| ())).unwrap();
    assert_eq!((get().preset.as_deref(), get().preset_effective.as_str()), (Some("hydrogen"), "kimi"));
    // 给界面的样子
    let v = serde_json::to_value(get()).unwrap();
    assert!(v.get("presetEffective").is_some() && v.get("preset").is_some());
}

/// 主角色第一句以后不变：`@` 点名只答一句（存在站主那一句里），对话的角色不动；整个后端只有新建对话时写 `role_uid`
#[test]
fn the_main_role_never_changes_after_the_first_message() {
    let (_dir, state) = app("hb-role-fixed");
    let conv = state.with_db(|c| store::create(c, "问", "pith", &[], None, None, NOW)).unwrap();
    state
        .with_db(|c| {
            let v = store::get(c, &conv)?;
            let body = run::you_body(c, &state.paths.root, &v, "请编辑看一下", "editor", "2026-12-05", None)?;
            store::add_message(c, &conv, "you", &body, NOW)?;
            run::save_reply(c, &conv, "editor", None, &serde_json::json!({ "paragraphs": ["好"] }), NOW).map(|_| ())
        })
        .unwrap();
    let v = state.with_db(|c| store::get(c, &conv)).unwrap();
    assert_eq!((v.role.as_str(), v.messages[0].body["role"].as_str(), v.messages[1].author.as_str()), ("pith", Some("editor"), "editor"));
    // 扫源码：写 role_uid 的 SQL 只有 store::create 那一条 INSERT
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push((p.to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let mut files = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let me = file!().rsplit('/').next().unwrap();
    let writes: Vec<String> = files
        .iter()
        .filter(|(p, _)| !p.ends_with(me))
        .flat_map(|(p, text)| text.lines().filter(|l| l.contains("role_uid") && (l.contains("UPDATE") || l.contains("INSERT") || l.contains("SET "))).map(move |l| format!("{p}: {}", l.trim())))
        .collect();
    assert_eq!(writes.len(), 1, "{writes:#?}");
    assert!(writes[0].contains("chat/store.rs") && writes[0].contains("INSERT INTO conversations"), "{writes:?}");
}

/// 0028：以前的对话升上来 preset 是 NULL（跟着角色），读得出来
#[test]
fn conversations_upgraded_to_0028_follow_their_role() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    crate::db::configure(&c).unwrap();
    crate::db::upgrade(&mut c, &crate::db::MIGRATIONS[..27], None).unwrap();
    c.execute("INSERT INTO conversations (uid, title, role_uid, kbs, created_at, updated_at) VALUES ('C1', '旧对话', 'editor', '[]', ?1, ?1)", [NOW]).unwrap();
    c.execute("INSERT INTO roles (uid, name, mark, line, prompt, model, position, created_at, updated_at) VALUES ('editor', '编辑', '编', '', '', 'step', 1, ?1, ?1)", [NOW]).unwrap();
    assert_eq!(crate::db::upgrade(&mut c, crate::db::MIGRATIONS, None).unwrap(), crate::db::latest());
    crate::search::attach_memory(&c).unwrap();
    let v = store::get(&c, "C1").unwrap();
    assert_eq!((v.preset, v.preset_effective.as_str(), v.role.as_str()), (None, "step", "editor"));
    store::set_preset(&c, "C1", Some("qwen")).unwrap();
    assert_eq!(store::get(&c, "C1").unwrap().preset_effective, "qwen");
}

/// 审核第 1 条：主角色是删掉了的自建角色（照 Picky 答）时，这段对话换过的预设照样管用，界面上显示的和真用的是同一个
#[test]
fn a_deleted_main_role_still_honours_the_conversation_preset() {
    let (_dir, state) = app("hb-deleted-role");
    let mine = state.with_db(|c| store::role_save(c, &role("导师", "step"), NOW)).unwrap();
    let conv = state.with_db(|c| store::create(c, "问", &mine.uid, &[], None, None, NOW)).unwrap();
    let get = || state.with_db(|c| store::get(c, &conv)).unwrap();
    let speaking = |author: &str| {
        state
            .with_db(|c| {
                let v = store::get(c, &conv)?;
                let who = run::speaker(c, &v, author)?;
                Ok((run::speaker_preset(&presets::load_in(c)?, &v, &who), who.main, who.role.uid))
            })
            .unwrap()
    };
    assert_eq!(get().preset_effective, "step");
    state.with_db(|c| store::set_preset(c, &conv, Some("qwen"))).unwrap();
    state.with_db(|c| store::role_delete(c, &mine.uid)).unwrap();
    // 角色删了：照 Picky 答，但还是主角色，换过的 qwen 照样用
    assert_eq!(get().preset_effective, "qwen");
    for author in ["", mine.uid.as_str()] {
        assert_eq!(speaking(author), ("qwen".to_string(), true, "pith".to_string()), "author={author:?}");
    }
    // 点名 Picky（别的角色）答一句：用 Picky 自己的
    assert_eq!(speaking("pith"), (DAILY.to_string(), false, "pith".to_string()));
    // 跟回角色：角色没了照 Picky 的
    state.with_db(|c| store::set_preset(c, &conv, None)).unwrap();
    assert_eq!((get().preset_effective.clone(), speaking("").0), (DAILY.to_string(), DAILY.to_string()));
}

/// 审核第 2、3 条：换成的就是主角色自己的预设存 NULL；撤销时原来那个预设删掉了，跟回角色、不报错
#[test]
fn switching_to_the_roles_own_preset_stores_null_and_undo_survives_a_deleted_preset() {
    let (_dir, state) = app("hb-preset-null");
    let conv = state.with_db(|c| store::create(c, "问", "pith", &[], None, None, NOW)).unwrap();
    let raw = || state.with_db(|c| store::preset_of(c, &conv)).unwrap();
    state.with_db(|c| store::set_preset(c, &conv, Some("qwen"))).unwrap();
    assert_eq!(raw().as_deref(), Some("qwen"));
    state.with_db(|c| store::set_preset(c, &conv, Some(DAILY))).unwrap();
    assert_eq!(raw(), None, "chat_set_preset 换成角色自己的：NULL");
    // chat_preset 工具：换成角色自己的，卡上存空的，做了是 NULL；撤销回到原来换过的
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
    // 再换一次，撤销前把原来的 qwen 删掉：撤销跟回角色（NULL），不报错
    let plan = env.change_plan("chat_preset", &serde_json::json!({ "preset": "英文 · Terra" })).unwrap();
    let done = env.change_apply(&plan, &[]).unwrap();
    assert_eq!(raw().as_deref(), Some("terra"));
    state.with_db(|c| presets::delete_preset(c, "qwen").map(|_| ())).unwrap();
    super::changes::undo(&state, &done.row.undo).unwrap();
    assert_eq!(raw(), None);
}

/// 审核第 4 条：升级前「日常」就被删了的库：角色填第一个认得的预设，就地改提示词存得进去
#[test]
fn without_the_daily_preset_roles_fall_back_to_the_first_one() {
    let (_dir, state) = app("hb-no-daily");
    state
        .with_db(|c| {
            presets::load_in(c)?;
            let rest: Vec<presets::Preset> = presets::recommended_presets().into_iter().filter(|p| p.id != DAILY).collect();
            crate::metadata::put_setting(c, presets::PRESETS_KEY, Some(&serde_json::to_string(&rest).unwrap()))
        })
        .unwrap();
    let first = presets::recommended_presets()[1].id.clone();
    let roles = state.with_db(|c| store::roles_list(c)).unwrap();
    assert!(roles.iter().all(|r| r.model == first), "{:?}", roles.iter().map(|r| r.model.clone()).collect::<Vec<_>>());
    let picky = state.with_db(|c| store::role_save(c, &store::Role { prompt: "新的".into(), ..store::role_get(c, "pith")? }, NOW)).unwrap();
    assert_eq!((picky.prompt.as_str(), picky.model.as_str()), ("新的", first.as_str()));
    let conv = state.with_db(|c| store::create(c, "问", "companion", &[], None, None, NOW)).unwrap();
    assert_eq!(state.with_db(|c| store::get(c, &conv)).unwrap().preset_effective, first);
    assert_eq!(book(&state).roles[1].preset, first);
}
