//! Agent 说明书和预设的新规则（2.0.0 第 15 期，`decisions/0061` 第 15 期，站主 12-05 定）：说明书的数据从清单来、
//! 自带技能改不了、复制的能改、改角色提示词下一句就生效；对话换的预设只管主角色、`@` 和 `ask_role` 用自己的、子代理用格子、
//! 改角色的预设只影响没换过的对话、新对话从角色起步、主角色第一句以后不变；0028 升级。

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::handbook::{self, Handbook};
use super::{run, store};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::catalog;
use crate::gateway::meter::Meter;
use crate::gateway::mock::{MockModel, Turn};
use crate::gateway::Request;
use crate::gateway::presets::{self, DAILY};
use crate::harness::crew::Crewed;
use crate::harness::perms::Level;
use crate::harness::tools::{Env, TOOLS, Toolbox};
use crate::harness::{self, Ctx, Event, Limits, prompt};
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
    assert_eq!((find.slot.as_str(), find.preset.as_str()), ("查和搜", presets::EMBER));
    assert_eq!(hb.crew[3].preset, presets::TERRA, "「审」那一格");
    // 「查」只有知识库、文献库的读工具
    assert!(find.tools.iter().all(|t| crate::harness::tools::FIND_TOOLS.contains(&t.name.as_str())));

    // 加一个角色：说明书里自己出现，预设、提示词照存的
    let mine = state.with_db(|c| store::role_save(c, &role("导师", "step"), NOW)).unwrap();
    let hb = book(&state);
    let r = hb.roles.iter().find(|r| r.uid == mine.uid).expect("新建的角色在说明书里");
    assert_eq!((r.preset.as_str(), r.preset_label.as_str(), r.prompt.as_str(), r.mark.as_str()), ("step", "长文阅读 · Step-5", "你是导师。", mine.mark.as_str()));
    assert_eq!(hb.roles.len(), 6);
    let picky = &hb.roles[0];
    assert_eq!((picky.uid.as_str(), picky.preset.as_str(), picky.avatar.as_deref()), ("pith", DAILY, Some("picky")), "内置角色没设预设：「日常」");
    assert!(!picky.mark.is_empty(), "头像字跟着角色交回");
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
    // 空正文不存（只有头的整份也一样）
    assert_eq!(handbook::save_user(&data, "write-skill", "  \n").unwrap_err(), "技能是空的。");
    assert_eq!(handbook::save_user(&data, "write-skill", "---\nname: write-skill\ndescription: x\n---\n").unwrap_err(), "技能是空的。");
    // 新建一份：名字照规矩；同名的文件夹已经在了（里面那份读不出名字）不盖
    handbook::save_user(&data, "fresh-one", "新的做法").unwrap();
    assert!(crate::plugins::user_skills(&data).iter().any(|s| s.name == "fresh-one" && s.body == "新的做法"));
    let class = crate::plugins::class_dir(&data, crate::plugins::CHAT);
    std::fs::create_dir_all(class.join("odd")).unwrap();
    std::fs::write(class.join("odd/SKILL.md"), "---\nname: someone-else\n---\n\n别人的\n").unwrap();
    assert!(handbook::save_user(&data, "odd", "盖掉").unwrap_err().contains("已经有"));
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
    assert_eq!((pk.main.model.api_model, pk.sub.model.api_model, pk.find.model.api_model, pk.review.model.api_model), ("qwen4-max", "claude-haiku-5-5", "muse-ember-1.0", "gpt-6.1-terra"));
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

// ---------- 插件的开关、新建站主的技能 ----------

/// 一个只说一句话的模型：记下每次给它的工具名
fn recorder(seen: Arc<Mutex<Vec<Vec<String>>>>) -> MockModel {
    let spec = catalog::model("anthropic/claude-haiku-5-5").unwrap();
    MockModel::with_brain(
        spec,
        Box::new(move |req: &Request| {
            seen.lock().unwrap().push(req.tools.iter().map(|t| t.name.clone()).collect());
            Turn::text("好了。")
        }),
    )
}

/// 子代理（照 App 里的 `run_crew`，环境是 App 的）拿到的工具名
fn crew_tools(state: &AppState, conv: &str, kind: Crewed) -> Vec<String> {
    let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let model = recorder(Arc::clone(&seen));
    let cancel = AtomicBool::new(false);
    let env = super::tests_perms::chat_env(state, conv, &cancel);
    let dir = temp_dir("hb-plugins-meter");
    let meter = Meter::new(&dir, 30.0, Default::default());
    let sink = |_: Event| {};
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: None, env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    harness::crew::run_crew(&ctx, kind, "看看".into(), None, "chat_sub");
    seen.lock().unwrap().first().cloned().unwrap_or_default()
}

/// 主对话的工具箱：和 App 里一样照权限、照关掉的插件
fn main_tools(state: &AppState) -> Vec<String> {
    Toolbox::for_chat(false).with_perms(&super::perms::load(state)).without_plugins(&plugins::off(state)).tools().into_iter().map(|t| t.name).collect()
}

const KINDS: fn() -> [Crewed; 5] = || [Crewed::Find, Crewed::Search, Crewed::Read, Crewed::Review, Crewed::Work(Vec::new())];

#[test]
fn a_plugin_switched_off_is_gone_from_every_toolbox() {
    let (_dir, state) = app("hb-plugin-web");
    let conv = state.with_db(|c| store::create(c, "问", "pith", &[], None, None, NOW)).unwrap();
    let web = |names: &[String]| names.iter().filter(|n| n.starts_with("web_")).cloned().collect::<Vec<_>>();
    assert!(!web(&main_tools(&state)).is_empty());
    assert!(!web(&crew_tools(&state, &conv, Crewed::Search)).is_empty());
    state.with_db(|c| plugins::set_in(c, "web", false).map(|_| ())).unwrap();
    assert_eq!(plugins::off(&state), ["web"]);
    assert!(web(&main_tools(&state)).is_empty(), "主对话");
    for kind in KINDS() {
        let key = kind.key();
        let tools = crew_tools(&state, &conv, kind);
        assert!(web(&tools).is_empty(), "子代理 {key}：{tools:?}");
    }
    // 系统提示的插件清单从工具箱出：没有「联网」那一行
    let tb = Crewed::Read.toolbox(false).without_plugins(&plugins::off(&state));
    assert!(!prompt::crew_system("read", &tb, None, false)[0].text.contains("- 联网："));
    // 说明书：角色、子代理的工具跟着没有；插件卡标着关了
    let hb = book(&state);
    assert!(web(&hb.roles[0].tools).is_empty() && hb.crew.iter().all(|c| c.tools.iter().all(|t| t.plugin != "web")));
    assert!(!hb.plugins.iter().find(|p| p.name == "web").unwrap().enabled);
    // 被请的角色：照 App 里的 ask_role 走一遍，它拿到的工具里也没有
    let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let cancel = AtomicBool::new(false);
    let mut env = super::tests_perms::chat_env(&state, &conv, &cancel);
    let guest_seen = Arc::clone(&seen);
    env.make_guest = Some(Box::new(move |_: &str| Ok((Box::new(recorder(Arc::clone(&guest_seen))) as Box<dyn crate::gateway::Model>, None))));
    let (o, _) = super::tests_perms::go(&env, &Toolbox::for_chat(false).without_plugins(&plugins::off(&state)), super::tests_perms::calls(vec![("ask_role", json!({ "role": "编辑", "question": "看看" }))]), "请编辑看看");
    assert!(super::tests_perms::results(&o).iter().all(|r| !r.contains("请不了")), "{:?}", super::tests_perms::results(&o));
    let guest = seen.lock().unwrap().first().cloned().expect("请到了");
    assert!(!guest.is_empty() && web(&guest).is_empty(), "被请的角色：{guest:?}");
    // 开回来又有（下一句就照新的）
    state.with_db(|c| plugins::set_in(c, "web", true).map(|_| ())).unwrap();
    assert!(plugins::off(&state).is_empty());
    assert!(!web(&main_tools(&state)).is_empty() && !web(&crew_tools(&state, &conv, Crewed::Search)).is_empty());
}

#[test]
fn switching_off_research_takes_its_command_skill_and_tools() {
    let (_dir, state) = app("hb-plugin-research");
    let data = state.paths.root.clone();
    // 先写一份报告：关了以后旧报告照样读得出来
    let (conv, report) = state
        .with_db(|c| {
            let kb = crate::kb::store::kb_create(c, "调查", "", NOW)?;
            crate::kb::store::material_add(c, &crate::kb::store::Material { kb: kb.clone(), kind: "note".into(), title: "公报".into(), body: "2023 年 6 月是 21.3%。".into(), ..Default::default() }, NOW)?;
            let p: i64 = c.query_row("SELECT MIN(id) FROM passages", [], |r| r.get(0)).map_err(crate::common::err)?;
            let conv = store::create(c, "失业率", "pith", std::slice::from_ref(&kb), None, None, NOW)?;
            let turns = vec![
                crate::gateway::Message { role: crate::gateway::Role::Assistant, parts: vec![crate::gateway::Part::ToolCall { call_id: "k".into(), name: "kb_search".into(), input: json!({ "query": "失业率" }), signature: None }] },
                crate::gateway::Message { role: crate::gateway::Role::User, parts: vec![crate::gateway::Part::ToolResult { call_id: "k".into(), output: format!("[P{p}] 2023 年 6 月是 21.3%"), is_error: false, images: vec![] }] },
            ];
            run::save_reply(c, &conv, "pith", None, &json!({ "paragraphs": ["21.3%"], "transcript": turns }), NOW)?;
            let input = json!({ "action": "new", "title": "失业率", "short": format!("21.3% [P{p}]。"), "blocks": [{ "type": "para", "text": format!("21.3% [P{p}]。") }], "sources": [{ "ref": format!("P{p}"), "title": "公报", "producer": "cn_gov_stats" }] });
            let seen = crate::report::Seen { handles: Default::default(), calcs: crate::report::saved_calcs(c, &conv)? };
            let saved = crate::report::write(c, &conv, &input, &seen, &Default::default(), NOW)?;
            Ok((conv, saved.card.uid))
        })
        .unwrap();
    state.with_db(|c| plugins::set_in(c, "research", false).map(|_| ())).unwrap();
    let off = plugins::off(&state);
    // `/research` 不认：一句短错，不当普通的话发
    let e = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "查一下", "pith", "2026-12-05", Some("/research"))).unwrap_err();
    assert_eq!(e, "「调查」关着。");
    // 技能不进名录、load_skill 读不到
    assert!(!run::skills_on(&data, None, &off).iter().any(|s| s.name == "research:survey"));
    assert!(run::skills_on(&data, None, &[]).iter().any(|s| s.name == "research:survey"));
    let cancel = AtomicBool::new(false);
    let mut env = super::tests_perms::chat_env(&state, &conv, &cancel);
    env.skills = run::skills_for(&data, None);
    assert!(env.skill("research:survey").is_err(), "这一回开头之后才关的也读不到");
    assert!(env.skill("project:write-skill").is_ok());
    // 工具：报告的三个都没有（入库那一行权限也不列）
    let tools = main_tools(&state);
    for t in ["report_write", "report_read", "source_rank"] {
        assert!(!tools.iter().any(|n| n == t), "{t}");
    }
    assert!(!state.with_db(|c| Ok(super::perms::table_in(c))).unwrap().iter().any(|r| r.plugin == "research"));
    assert!(state.with_db(|c| Ok(super::perms::table_in(c))).unwrap().iter().any(|r| r.plugin == "library"));
    // 旧报告照样读得出来
    let v = state.with_db(|c| crate::report::render::view(c, &report, None)).unwrap();
    assert_eq!(v.title, "失业率");
    // 「先问」跟着没有：读进过调查技能的旧对话，上网搜不拦
    let loaded = "（站主用了 /research:survey：这一回先照下面这份技能做。）\n查失业率";
    // 另一段还没有报告的对话（有报告的本来就不拦）；不拦的搜一下（测试里不联网，交回出错）
    let fresh = state.with_db(|c| store::create(c, "另一段", "pith", &[], None, None, NOW)).unwrap();
    let plain = super::tests_perms::scripted(&state, &fresh, &cancel, super::tests_perms::nobody());
    let gated = |tb: &Toolbox| {
        let (o, _) = super::tests_perms::go(&plain, tb, super::tests_perms::calls(vec![("web_search", json!({ "query": "失业率" }))]), loaded);
        super::tests_perms::results(&o).iter().any(|r| r.starts_with("先用 ASK 卡问站主"))
    };
    assert!(gated(&Toolbox::for_chat(false)), "开着时拦");
    assert!(!gated(&Toolbox::for_chat(false).without_plugins(&off)), "关了不拦");
    // 开回来：命令又认
    state.with_db(|c| plugins::set_in(c, "research", true).map(|_| ())).unwrap();
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "查一下", "pith", "2026-12-05", Some("/research"))).unwrap();
    assert_eq!(body["command"], "research:survey");
}

#[test]
fn an_engine_group_can_be_switched_off_and_required_ones_cannot() {
    let (_dir, state) = app("hb-plugin-pdf");
    state.with_db(|c| plugins::set_in(c, "pdf", false).map(|_| ())).unwrap();
    let tb = Toolbox::for_chat(true).without_plugins(&plugins::off(&state));
    assert!(tb.tools().iter().all(|t| t.plugin != "pdf" && !t.name.starts_with("pdf_")));
    assert!(Crewed::Read.toolbox(false).without_plugins(&plugins::off(&state)).tools().iter().all(|t| !t.name.starts_with("pdf_")));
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
        assert_eq!((p.title.as_str(), p.icon.as_str(), p.required, p.command.as_ref()), (b.title.as_str(), b.icon.as_str(), b.required, b.command.as_ref()));
        assert_eq!(p.enabled, p.name != "excel", "{}", p.name);
        assert_eq!(p.skills, b.skills.iter().map(|s| s.name.clone()).collect::<Vec<_>>());
        assert!(p.tools.iter().all(|t| t.plugin == p.name));
        for t in &b.tools {
            assert!(p.tools.iter().any(|x| &x.name == t), "{} 少了 {t}", p.name);
        }
    }
    let research = hb.plugins.iter().find(|p| p.name == "research").unwrap();
    assert_eq!((research.command.as_deref(), research.skills.as_slice()), (Some("/research"), ["research:survey".to_string()].as_slice()));
    let v = serde_json::to_value(&hb).unwrap();
    assert!(v["plugins"][0].get("required").is_some() && v["plugins"][0].get("enabled").is_some());
}

#[test]
fn the_simulated_model_survives_a_missing_tool() {
    let (_dir, state) = app("hb-plugin-brain");
    let conv = state.with_db(|c| store::create(c, "问", "pith", &[], None, None, NOW)).unwrap();
    state.with_db(|c| plugins::set_in(c, "web", false).map(|_| ())).unwrap();
    let cancel = AtomicBool::new(false);
    let env = super::tests_perms::chat_env(&state, &conv, &cancel);
    let tb = Toolbox::for_chat(false).without_plugins(&plugins::off(&state));
    let (o, _) = super::tests_perms::go(&env, &tb, harness::brain::brain(), "网上最新的说法是什么");
    assert!(super::tests_perms::results(&o).iter().any(|r| r.contains("没有叫 web_search 的工具")), "{:?}", super::tests_perms::results(&o));
}

#[test]
fn a_new_skill_of_your_own() {
    let (_dir, state) = app("hb-new-skill");
    let data = state.paths.root.clone();
    let made = handbook::create_user(&data, " Tidy notes ", "# 整理笔记\n\n把这周的笔记按主题分好。\n\n1. 先列主题").unwrap();
    assert_eq!((made.name.as_str(), made.origin.as_str()), ("tidy-notes", "user"), "名字照规矩整理");
    // 文件头自动带名字和一句话（和「复制一份」的写法一样）
    let file = crate::plugins::class_dir(&data, crate::plugins::CHAT).join("tidy-notes/SKILL.md");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("---\nname: tidy-notes\ndescription: \"把这周的笔记按主题分好。\"\n---\n\n# 整理笔记"), "{text}");
    // 列得出来：说明书「你的」、/ 单子、对话里 /名字 能用
    let hb = book(&state);
    let card = hb.skills.iter().find(|s| s.name == "tidy-notes").expect("说明书里有");
    assert_eq!((card.origin.as_str(), card.editable, card.description.as_str()), ("user", true, "把这周的笔记按主题分好。"));
    assert!(run::skills_on(&data, None, &[]).iter().any(|s| s.name == "tidy-notes"));
    let conv = state.with_db(|c| store::create(c, "问", "pith", &[], None, None, NOW)).unwrap();
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "整理一下", "pith", "2026-12-05", Some("/tidy-notes"))).unwrap();
    assert_eq!(body["command"], "tidy-notes");
    assert!(body["sent"].as_str().unwrap().contains("先列主题"));
    // 重名的拒（不盖）；名字不合规矩的拒；空正文拒
    assert!(handbook::create_user(&data, "tidy-notes", "换掉").unwrap_err().contains("已经有"));
    assert!(std::fs::read_to_string(&file).unwrap().contains("先列主题"), "没盖掉");
    for bad in ["两个字", "x/y", "-a", "", "project:write-skill"] {
        assert!(handbook::create_user(&data, bad, "正文").is_err(), "{bad}");
    }
    assert!(handbook::create_user(&data, "write-skill", "正文").is_ok(), "和自带的同名（去掉插件前缀）能建");
    assert_eq!(handbook::create_user(&data, "empty-one", " \n ").unwrap_err(), "技能是空的。");
    assert!(!crate::plugins::class_dir(&data, crate::plugins::CHAT).join("empty-one/SKILL.md").exists());
}

#[test]
fn skills_left_to_the_user_stay_out_of_the_catalog_but_answer_their_command() {
    let (_dir, state) = app("hb-skill-manual");
    let data = state.paths.root.clone();
    handbook::create_user(&data, "tidy", "# 整理\n\n把笔记按主题分好。").unwrap();
    let conv = state.with_db(|c| store::create(c, "问", "pith", &[], None, None, NOW)).unwrap();
    // 名录：和 App 里一样（chat::run 组系统提示）从能用的技能里去掉「自己决定用」关掉的
    let catalog = |state: &AppState| {
        let general: Vec<plugins::Skill> = run::skills_on(&data, None, &plugins::off(state)).into_iter().filter(|s| s.origin != "project").collect();
        let listed = plugins::listed(&general, &plugins::manual(state));
        prompt::system_for(&state.with_db(|c| store::main_role(c, "pith")).unwrap(), &Toolbox::for_chat(false), &listed, None)[0].text.clone()
    };
    let text = catalog(&state);
    assert!(text.contains("- research:survey：") && text.contains("- tidy："), "默认开着");
    let hb = book(&state);
    assert!(hb.plugins.iter().all(|p| p.auto) && hb.skills.iter().all(|s| s.auto));

    // 关掉「调查」的：名录里没有，/research 照常读进来，工具照旧
    let hb = state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin("research"), false)).unwrap();
    assert_eq!(hb, ["research:survey"]);
    assert_eq!(plugins::manual(&state), ["research:survey"]);
    let text = catalog(&state);
    assert!(!text.contains("research:survey") && text.contains("- tidy："), "{text}");
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "查一下", "pith", "2026-12-05", Some("/research"))).unwrap();
    assert_eq!(body["command"], "research:survey");
    assert!(body["sent"].as_str().unwrap().contains("## 审"), "全文读进来了");
    let cancel = AtomicBool::new(false);
    let mut env = super::tests_perms::chat_env(&state, &conv, &cancel);
    env.skills = run::skills_on(&data, None, &[]);
    assert!(env.skill("research:survey").is_ok(), "load_skill 照常");
    assert!(main_tools(&state).iter().any(|t| t == "report_write"), "工具不受影响");
    let hb = book(&state);
    assert!(!hb.plugins.iter().find(|p| p.name == "research").unwrap().auto && hb.plugins.iter().find(|p| p.name == "project").unwrap().auto);
    assert!(!hb.skills.iter().find(|s| s.name == "research:survey").unwrap().auto);

    // 站主的技能一条一个；/名字 照常
    state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Skill("tidy"), false)).unwrap();
    assert!(!catalog(&state).contains("- tidy："));
    let body = state.with_db(|c| run::you_body(c, &data, &store::get(c, &conv)?, "整理", "pith", "2026-12-05", Some("/tidy"))).unwrap();
    assert_eq!(body["command"], "tidy");
    assert!(!book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().auto);

    // 只有工具的插件、不认得的：拒；存了不认得的读的时候丢掉
    assert!(state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin("web"), false)).unwrap_err().contains("没有技能"));
    assert!(state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin("nope"), false)).is_err());
    assert!(state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Skill("research:survey"), false)).is_err(), "自带的跟着插件");
    state.with_db(|c| crate::metadata::put_setting(c, plugins::MANUAL_KEY, Some(r#"["research:nope","tidy","tidy","a b"]"#))).unwrap();
    assert_eq!(plugins::manual(&state), ["tidy"]);

    // 删掉的技能：开关一起拿掉；开回来名录又有
    state.with_db(|c| handbook::delete_user(c, &data, "tidy")).unwrap();
    assert!(plugins::manual(&state).is_empty() && !plugins::user_skills(&data).iter().any(|s| s.name == "tidy"));
    assert!(!crate::plugins::class_dir(&data, crate::plugins::CHAT).join("tidy").exists());
    assert!(state.with_db(|c| handbook::delete_user(c, &data, "tidy")).is_err());
    state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin("research"), true)).unwrap();
    assert!(catalog(&state).contains("- research:survey："));
}

#[test]
fn your_skill_keeps_the_icon_you_pick() {
    let (_dir, state) = app("hb-skill-icon");
    let data = state.paths.root.clone();
    handbook::create_user(&data, "tidy", "# 整理\n\n把笔记按主题分好。").unwrap();
    assert_eq!(book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().icon, "", "没挑是空的");
    handbook::set_icon(&data, "tidy", "scale").unwrap();
    let file = crate::plugins::class_dir(&data, crate::plugins::CHAT).join("tidy/SKILL.md");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("---\nname: tidy\ndescription: \"把笔记按主题分好。\"\nicon: scale\n---\n\n# 整理"), "{text}");
    assert_eq!(book(&state).skills.iter().find(|s| s.name == "tidy").unwrap().icon, "scale");
    // 换一个：只一行 icon；改正文图标留着；拿掉
    handbook::set_icon(&data, "tidy", "pen").unwrap();
    handbook::save_user(&data, "tidy", "# 整理\n\n新的做法。").unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.matches("icon:").count(), 1);
    assert!(text.contains("icon: pen") && text.contains("新的做法"), "{text}");
    assert_eq!(run::skills_on(&data, None, &[]).iter().find(|s| s.name == "tidy").unwrap().icon, "pen", "/ 单子");
    handbook::set_icon(&data, "tidy", "").unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("icon:"));
    assert!(handbook::set_icon(&data, "tidy", "rocket").unwrap_err().contains("没有"));
    assert!(handbook::set_icon(&data, "nope", "pen").is_err());
    // 没有 --- 头的旧文件：补一个头
    std::fs::create_dir_all(file.parent().unwrap().with_file_name("bare")).unwrap();
    std::fs::write(file.parent().unwrap().with_file_name("bare").join("SKILL.md"), "# 光秃秃\n\n一段。").unwrap();
    handbook::set_icon(&data, "bare", "flag").unwrap();
    let s = plugins::user_skills(&data).into_iter().find(|s| s.name == "bare").unwrap();
    assert_eq!((s.icon.as_str(), s.body.as_str()), ("flag", "# 光秃秃\n\n一段。"));
    // 头没闭合的旧文件：读的时候整份是正文；换图标不丢字，拿掉图标不动文件
    let open = file.parent().unwrap().with_file_name("open");
    std::fs::create_dir_all(&open).unwrap();
    let old = "---\nname: open\n# 忘了收头\n\n一段。";
    std::fs::write(open.join("SKILL.md"), old).unwrap();
    handbook::set_icon(&data, "open", "").unwrap();
    assert_eq!(std::fs::read_to_string(open.join("SKILL.md")).unwrap(), old);
    handbook::set_icon(&data, "open", "pen").unwrap();
    let s = plugins::user_skills(&data).into_iter().find(|s| s.name == "open").unwrap();
    assert_eq!((s.icon.as_str(), s.body.as_str()), ("pen", old));
}

#[test]
fn plugin_cards_carry_the_flow_and_tool_effects() {
    let (_dir, state) = app("hb-plugin-flow");
    let hb = book(&state);
    let r = hb.plugins.iter().find(|p| p.name == "research").unwrap();
    assert_eq!((r.icon.as_str(), r.flow.len()), ("research", 8));
    assert_eq!(r.flow, plugins::builtin().iter().find(|p| p.name == "research").unwrap().flow);
    assert!(hb.plugins.iter().filter(|p| p.name != "research").all(|p| p.flow.is_empty()));
    let effect = |name: &str| hb.plugins.iter().flat_map(|p| &p.tools).find(|t| t.name == name).map(|t| t.effect).unwrap();
    assert_eq!((effect("kb_search"), effect("library_update"), effect("web_search"), effect("delegate")), ("read", "write", "paid", "paid"));
    let v = serde_json::to_value(&hb).unwrap();
    assert_eq!(v["plugins"][9]["flow"][0], json!({ "kind": "step", "skill": "research:survey", "heading": "问" }));
    assert!(v["plugins"][0]["tools"][0]["effect"].is_string() && v["skills"][0].get("icon").is_some() && v["skills"][0].get("auto").is_some());
}
