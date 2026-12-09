//! 项目（fresh）：三种类型的骨架、有东西的只挂上、`.pith` 认回来、加一种类型只加文件夹、删项目对话还在；
//! 交接（第 3 期）：编号、读过才换 HANDOFF.md、挂上的项目只多 tasks/、接回来种报告、模拟模型走一遍。
//! 升级、导出恢复带上这三张表：`transfer/tests.rs` 的 rich_library 调 `sample`。

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::init::{self, How, Request, Templates};
use super::roots::Fence;
use super::store;
use crate::db::tests::{memory_db, temp_dir};

const NOW: &str = "2026-12-03T10:00:00.000Z";

/// 样本：一个挂上的项目（路径是假的）、挂了一个只读的文件夹，第一段对话属于它
pub(crate) fn sample(c: &Connection) {
    let uid = store::insert(c, &store::New { name: "国富论读书会".into(), slug: "wn-club".into(), kind: Some("research".into()), root: "/fixture/Studio/wn-club".into(), kbs: vec![], ..Default::default() }, NOW).unwrap();
    store::folder_add(c, &uid, "/fixture/data/wn", false, NOW).unwrap();
    let conv: String = c.query_row("SELECT uid FROM conversations ORDER BY id LIMIT 1", [], |r| r.get(0)).unwrap();
    store::set_conversation(c, &conv, Some(&uid)).unwrap();
    // 交出去过一张、接回来了（2.0.0 第 3 期）
    c.execute(
        "INSERT INTO project_tasks (project_id, number, title, dir, base_commit, handed_at, taken_at) SELECT id, 1, '文献综述', 'tasks/001-lit-review', NULL, ?1, ?1 FROM projects WHERE uid = ?2",
        rusqlite::params![NOW, uid],
    )
    .unwrap();
}

struct World {
    _dir: crate::db::tests::TempDir,
    home: PathBuf,
    data: PathBuf,
    fence: Fence,
    c: Connection,
}

fn world(name: &str) -> World {
    let dir = temp_dir(name);
    let home = dir.canonicalize().unwrap();
    let data = home.join("Pith Dev");
    std::fs::create_dir_all(&data).unwrap();
    World { fence: Fence::new(&home, &data), home, data, c: memory_db(), _dir: dir }
}

fn req(path: &Path, name: &str, slug: &str, kind: Option<&str>) -> Request {
    Request { path: Some(path.to_string_lossy().into_owned()), name: name.into(), slug: slug.into(), kind: kind.map(str::to_string), answers: Default::default() }
}

/// 文件夹里的全部东西（相对路径；软链接写成「→ 指向」，不跟进去）
fn tree(root: &Path) -> Vec<String> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
            let meta = std::fs::symlink_metadata(&p).unwrap();
            if meta.file_type().is_symlink() {
                out.push(format!("{rel} → {}", std::fs::read_link(&p).unwrap().display()));
            } else if meta.is_dir() {
                if rel == ".git" {
                    out.push(".git/".into());
                    continue;
                }
                out.push(format!("{rel}/"));
                walk(base, &p, out);
            } else {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

#[test]
fn templates_have_three_kinds_with_their_files() {
    let t = Templates::builtin();
    let kinds = t.kinds();
    assert_eq!(kinds.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["code", "work", "research"]);
    assert_eq!(kinds.iter().map(|k| k.git).collect::<Vec<_>>(), [true, false, false], "只有 Code 类用 Git");
    for k in &kinds {
        assert!(k.questions.len() >= 3, "{} 要问站主两三句", k.id);
        for q in &k.questions {
            assert!(!q.default.is_empty(), "{}.{} 有默认回答", k.id, q.key);
        }
    }
}

#[test]
fn empty_folders_get_the_whole_skeleton_per_kind() {
    let w = world("proj-skeleton");
    let base = w.home.join("Documents/Studio");
    for kind in ["code", "work", "research"] {
        let root = base.join(format!("demo-{kind}"));
        let mut r = req(&root, &format!("演示 {kind}"), &format!("demo-{kind}"), Some(kind));
        r.answers.insert("stack".into(), "Rust 和 TypeScript".into());
        let made = init::create(&w.c, &w.fence, &base, &Templates::builtin(), &r, NOW).unwrap();
        assert_eq!(made.how, How::Initialized);
        assert!(made.project.initialized && made.project.kind.as_deref() == Some(kind));
        let mut want = vec![
            ".agents/", ".agents/skills → ../skills", ".claude/", ".claude/skills → ../skills", ".pith/", ".pith/project.json", "AGENTS.md → CLAUDE.md", "CLAUDE.md", "HANDOFF.md", "ROADMAP.md", "docs/", "docs/decisions/", "inbox/",
            "scripts/", "skills/", "skills/pith/", "skills/pith/SKILL.md", "tasks/",
        ];
        if kind == "code" {
            want.extend([".git/", ".gitignore"]);
        }
        want.sort();
        assert_eq!(tree(&root), want, "{kind} 的骨架");
        assert!(!root.join("README.md").exists(), "不带 README.md");
        let claude = std::fs::read_to_string(root.join("CLAUDE.md")).unwrap();
        assert!(claude.contains(&format!("演示 {kind}")) && claude.contains(&format!("demo-{kind}")) && claude.contains("2026-12-03"), "占位符换好了");
        assert!(!claude.contains("{{"), "没有剩下的占位符");
        assert!(claude.contains("Rust 和 TypeScript"), "站主的回答写进去了");
        assert_eq!(std::fs::read_to_string(root.join("AGENTS.md")).unwrap(), claude, "AGENTS.md 指向 CLAUDE.md");
        assert_eq!(init::read_marker(&root).as_deref(), Some(made.project.uid.as_str()), ".pith 记着 uid");
        if kind == "code" {
            assert!(claude.contains("不 push") && claude.contains("不往系统的 Python"), "Git Plan 和运行环境");
            let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
            assert!(ignore.contains(".pith/") && ignore.contains("materials/"));
            let log = std::process::Command::new("git").args(["rev-list", "--all", "--count"]).current_dir(&root).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "0", "git init 了、没有提交");
        } else {
            assert!(claude.contains("不用 Git"));
        }
    }
}

#[test]
fn folders_with_things_are_only_attached() {
    let w = world("proj-attach");
    let root = w.home.join("Documents/Forge/pith");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("README.md"), "原来的").unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    let before = tree(&root);
    let made = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "Pith", "pith", Some("code")), NOW).unwrap();
    assert_eq!(made.how, How::Attached);
    assert!(!made.project.initialized && made.wrote.is_empty() && made.git.is_none());
    assert_eq!(tree(&root), before, "一个文件没加（含 .pith/）");
    assert!(made.describe().contains("一个文件没加"));
    // 只有 .DS_Store 的算空：写骨架
    let blank = w.home.join("Documents/Studio/blank");
    std::fs::create_dir_all(&blank).unwrap();
    std::fs::write(blank.join(".DS_Store"), "x").unwrap();
    let made = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&blank, "空的", "blank", Some("work")), NOW).unwrap();
    assert_eq!(made.how, How::Initialized);
    // 空文件夹不选类型：不写
    let other = w.home.join("Documents/Studio/other");
    assert!(init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&other, "别的", "other", None), NOW).unwrap_err().contains("类型"));
    assert!(!other.exists());
}

#[test]
fn rules_refuse_nesting_home_data_and_taken_folders() {
    let w = world("proj-rules");
    let t = Templates::builtin();
    let make = |p: &Path, slug: &str| init::create(&w.c, &w.fence, &w.home, &t, &req(p, slug, slug, Some("work")), NOW);
    let a = w.home.join("Documents/Studio/a");
    make(&a, "a").unwrap();
    assert!(make(&a.join("inner"), "inner").unwrap_err().contains("套在一起"));
    assert!(make(&w.home.join("Documents/Studio"), "studio").unwrap_err().contains("套在一起"));
    assert!(make(&w.home, "home").unwrap_err().contains("家目录"));
    assert!(make(&w.data, "data").unwrap_err().contains("数据目录"));
    assert!(make(&w.data.join("backups"), "backups").unwrap_err().contains("数据目录"));
    assert!(make(&w.home.join("Zotero"), "zotero").unwrap_err().contains("Zotero"));
    assert!(make(Path::new("/"), "root").is_err());
    assert_eq!(store::list(&w.c).unwrap().len(), 1, "被拒的一个都没记");
    assert!(!w.home.join("Zotero").exists() && !w.data.join("backups").exists(), "被拒的一个文件没写");
    // 开发版的默认位置：数据目录下的 Studio
    let home_default = init::default_home(None, &w.home, &w.data);
    assert_eq!(home_default, w.data.join("Studio"));
    let r = Request { path: None, name: "默认位置".into(), slug: "here".into(), kind: Some("code".into()), answers: Default::default() };
    let made = init::create(&w.c, &w.fence, &home_default, &t, &r, NOW).unwrap();
    assert_eq!(Path::new(&made.project.root), w.data.join("Studio/here"));
    // 设置里改过默认位置
    assert_eq!(init::default_home(Some("~/Elsewhere".into()), &w.home, &w.data), w.home.join("Elsewhere"));
    // 挂的文件夹也算占着
    store::folder_add(&w.c, &made.project.uid, &w.home.join("shared").to_string_lossy(), false, NOW).unwrap();
    assert!(make(&w.home.join("shared/sub"), "sub").unwrap_err().contains("套在一起"));
}

#[test]
fn moved_folders_are_recognized_by_their_marker() {
    let w = world("proj-relink");
    let t = Templates::builtin();
    let old = w.home.join("Documents/Studio/wn");
    let made = init::create(&w.c, &w.fence, &w.home, &t, &req(&old, "读书", "wn", Some("research")), NOW).unwrap();
    assert!(!store::get(&w.c, &made.project.uid).unwrap().missing);
    let new = w.home.join("Archive/wn");
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    std::fs::rename(&old, &new).unwrap();
    assert!(store::get(&w.c, &made.project.uid).unwrap().missing, "文件夹不在了");
    let back = init::create(&w.c, &w.fence, &w.home, &t, &req(&new, "随便", "whatever", None), NOW).unwrap();
    assert_eq!(back.how, How::Relinked);
    assert_eq!(back.project.uid, made.project.uid);
    assert_eq!(Path::new(&back.project.root), new.as_path());
    assert!(!back.project.missing && back.project.name == "读书", "认回来，名字不变");
    assert_eq!(store::list(&w.c).unwrap().len(), 1);
    // 再挂一次同一个：已经是了
    assert!(init::create(&w.c, &w.fence, &w.home, &t, &req(&new, "随便", "whatever", None), NOW).unwrap_err().contains("已经是项目"));
    // 记录删了，文件夹还在：再挂回来沿用原来的 uid
    store::remove(&w.c, &made.project.uid).unwrap();
    let again = init::create(&w.c, &w.fence, &w.home, &t, &req(&new, "读书", "wn", None), NOW).unwrap();
    assert_eq!((again.how, again.project.uid.as_str(), again.project.initialized), (How::Attached, made.project.uid.as_str(), true));
}

#[test]
fn a_fourth_kind_is_just_a_folder() {
    let w = world("proj-fourth");
    let src = w.home.join("templates");
    // 照编进来的三种复制一份，再加一种「design」
    let builtin = Path::new(env!("CARGO_MANIFEST_DIR")).join("defaults/init");
    for e in std::fs::read_dir(&builtin).unwrap().flatten() {
        let to = src.join(e.file_name());
        std::fs::create_dir_all(&to).unwrap();
        for f in std::fs::read_dir(e.path()).unwrap().flatten() {
            std::fs::copy(f.path(), to.join(f.file_name())).unwrap();
        }
    }
    let design = src.join("design");
    std::fs::create_dir_all(design.join("docs")).unwrap();
    std::fs::write(design.join("kind.json"), r#"{ "name": "Design", "line": "出画面", "order": 4, "questions": [{ "key": "stack", "ask": "用什么画", "default": "Visual Atelier" }] }"#).unwrap();
    for f in ["CLAUDE.md", "HANDOFF.md", "ROADMAP.md"] {
        std::fs::write(design.join(f), format!("# {f} — {{{{name}}}}\n\n{{{{stack}}}}\n")).unwrap();
    }
    std::fs::write(design.join("docs/brief.md"), "# 简报 {{slug}}\n").unwrap();
    // 缺 ROADMAP.md 的不算一种
    std::fs::create_dir_all(src.join("broken")).unwrap();
    std::fs::write(src.join("broken/kind.json"), r#"{ "name": "Broken" }"#).unwrap();
    std::fs::write(src.join("broken/CLAUDE.md"), "x").unwrap();
    let t = Templates::from_dir(&src);
    assert_eq!(t.kinds().iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["code", "work", "research", "design"]);
    let root = w.home.join("Documents/Studio/poster");
    let made = init::create(&w.c, &w.fence, &w.home, &t, &req(&root, "海报", "poster", Some("design")), NOW).unwrap();
    assert_eq!(made.how, How::Initialized);
    assert_eq!(std::fs::read_to_string(root.join("CLAUDE.md")).unwrap(), "# CLAUDE.md — 海报\n\nVisual Atelier\n");
    assert_eq!(std::fs::read_to_string(root.join("docs/brief.md")).unwrap(), "# 简报 poster\n");
    assert!(!root.join(".git").exists() && !root.join("kind.json").exists());
}

#[test]
fn removing_a_project_keeps_its_conversations_and_files() {
    let w = world("proj-remove");
    let root = w.home.join("Documents/Studio/x");
    let made = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "x", "x", Some("work")), NOW).unwrap();
    let conv = crate::chat::store::create(&w.c, "在项目里问一句", "pith", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&made.project.uid)).unwrap();
    assert_eq!(crate::chat::store::get(&w.c, &conv).unwrap().project.as_deref(), Some(made.project.uid.as_str()));
    assert_eq!(store::of_conversation(&w.c, &conv).unwrap().unwrap().uid, made.project.uid);
    let listed = crate::chat::store::list(&w.c).unwrap();
    assert_eq!(listed.iter().find(|s| s.uid.as_deref() == Some(conv.as_str())).unwrap().project.as_deref(), Some(made.project.uid.as_str()));
    let before = tree(&root);
    store::remove(&w.c, &made.project.uid).unwrap();
    assert!(store::list(&w.c).unwrap().is_empty());
    let after = crate::chat::store::get(&w.c, &conv).unwrap();
    assert_eq!(after.project, None, "对话还在，变成没有项目的");
    assert_eq!(tree(&root), before, "文件夹一个字不动");
}

#[test]
fn updates_and_folders() {
    let w = world("proj-update");
    let root = w.home.join("Documents/Studio/y");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "y", "y", Some("code")), NOW).unwrap().project;
    let patch = store::Patch { name: Some("  新名字 ".into()), kbs: Some(vec!["kb1".into()]), suggest_handoff: Some(false), kind: Some(String::new()), ..Default::default() };
    let p2 = store::update(&w.c, &p.uid, &patch, NOW).unwrap();
    assert_eq!((p2.name.as_str(), p2.kbs.clone(), p2.suggest_handoff, p2.kind.clone()), ("新名字", vec!["kb1".to_string()], false, None));
    assert!(store::update(&w.c, &p.uid, &store::Patch { slug: Some("Bad Slug".into()), ..Default::default() }, NOW).is_err());
    assert!(store::update(&w.c, &p.uid, &store::Patch { kind: Some("nope".into()), ..Default::default() }, NOW).is_err());
    let data = w.home.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let d = data.to_string_lossy().into_owned();
    store::folder_add(&w.c, &p.uid, &d, false, NOW).unwrap();
    assert!(store::folder_add(&w.c, &p.uid, &d, true, NOW).is_err(), "同一个文件夹挂两次");
    store::folder_set(&w.c, &p.uid, &d, true, NOW).unwrap();
    let got = store::get(&w.c, &p.uid).unwrap();
    assert_eq!(got.folders, vec![store::Folder { path: d.clone(), writable: true, missing: false }]);
    store::folder_remove(&w.c, &p.uid, &d, NOW).unwrap();
    assert!(store::get(&w.c, &p.uid).unwrap().folders.is_empty());
}

#[test]
fn context_layers_for_a_project() {
    let w = world("proj-context");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("code")), NOW).unwrap().project;
    let block = super::context::system_block(&p, &Templates::builtin().kinds());
    assert!(block.starts_with("这段对话属于项目「小工具」（Code，出软件；英文短名 z）。"));
    assert!(block.contains("主文件夹里的 CLAUDE.md") && block.contains("# CLAUDE.md — 小工具"));
    let env = super::context::env_note(&p);
    assert!(env.contains("主文件夹") && env.contains("git 在 main"), "{env}");
    std::fs::write(root.join("inbox/资料.pdf"), "x").unwrap();
    std::fs::write(root.join("inbox/资料.pdf.md"), "来源").unwrap();
    assert!(super::context::env_note(&p).contains("暂存箱（inbox/）里有 1 份"));
    // /init 的指示：不在项目里列出三种类型和要问的；在项目里说不用再起
    let t = Templates::builtin();
    let note = super::context::command_note("init", None, &t, &w.data.join("Studio")).unwrap();
    assert!(note.contains("ask_user") && note.contains("project_init") && note.contains("code（Code，出软件）") && note.contains("research"));
    assert!(super::context::command_note("init", Some(&p), &t, &w.data).unwrap().contains("已经属于项目「小工具」"));
    assert!(super::context::command_note("nope", None, &t, &w.data).is_none());
    // 文件夹不在了
    std::fs::rename(&root, w.home.join("gone")).unwrap();
    let p = store::get(&w.c, &p.uid).unwrap();
    assert!(super::context::env_note(&p).contains("不在了"));
}

/// 起项目的 Env：一个库、这次测试的规矩（`ChatEnv::project_init` 的做法）
struct InitEnv {
    c: std::sync::Mutex<Connection>,
    fence: Fence,
    home_default: PathBuf,
    conv: String,
}

impl crate::harness::tools::Env for InitEnv {
    /// ASK 卡：答之前什么都没建；挑第一项（Code，推荐的）
    fn ask(&self, gate: &crate::harness::ask::Gate) -> crate::harness::ask::Reply {
        assert!(store::list(&self.c.lock().unwrap()).unwrap().is_empty(), "答之前什么都没建");
        let items = gate.card.questions.iter().map(|q| crate::harness::ask::Picked { picked: vec![q.options[0].label.clone()], ..Default::default() }).collect();
        crate::harness::ask::Reply::Answered(crate::harness::ask::Answer { skipped: false, items, ..Default::default() })
    }
    fn project_init(&self, req: &Request) -> Result<String, String> {
        let c = self.c.lock().unwrap();
        if let Some(p) = store::of_conversation(&c, &self.conv)? {
            return Err(format!("这段对话已经属于项目「{}」了。", p.name));
        }
        let made = init::create(&c, &self.fence, &self.home_default, &Templates::builtin(), req, NOW)?;
        store::set_conversation(&c, &self.conv, Some(&made.project.uid))?;
        Ok(made.describe())
    }
    fn library_search(&self, _query: &str, _limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        Ok(vec![])
    }
    fn library_item(&self, _id: i64) -> Result<String, String> {
        Err("没有".into())
    }
    fn kb_search(&self, _query: &str, _limit: usize, _vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        Ok(Default::default())
    }
    fn kb_read(&self, _req: &crate::harness::tools::KbRead) -> Result<String, String> {
        Err("没有".into())
    }
    fn kb_chapter(&self, _passage: i64) -> Result<(String, String), String> {
        Err("没有".into())
    }
    fn web_search(&self, _query: &str, _limit: usize) -> Result<(String, usize), String> {
        Err("没有".into())
    }
    fn web_fetch(&self, _ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("没有".into())
    }
}

/// `/init` 走一遍（开发版的模拟模型）：问题卡 → 站主答 → project_init 在默认位置写好骨架、这段对话属于它；项目里的对话没有这个工具
#[test]
fn init_command_runs_through_the_loop() {
    use crate::chat::{run, store as chats};
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    let w = world("proj-init-loop");
    let conv = chats::create(&w.c, "/init", "pith", &[], None, None, NOW).unwrap();
    let role = chats::role_get(&w.c, "pith").unwrap();
    let home_default = init::default_home(None, &w.home, &w.data);
    assert_eq!(home_default, w.data.join("Studio"), "测试的默认位置在数据目录下，不碰 ~/Documents/Studio");
    let World { _dir, home, data, fence, c } = w;
    let env = InitEnv { c: std::sync::Mutex::new(c), fence, home_default: home_default.clone(), conv: conv.clone() };
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    assert!(Toolbox::for_chat(false).has("project_init") && !Toolbox::for_chat(true).has("project_init"), "只在还没有项目的对话里给");
    let ask = |text: &str, command: Option<&str>| {
        let (toolbox, history) = {
            let c = env.c.lock().unwrap();
            let you = run::you_body(&c, &data, &chats::get(&c, &conv).unwrap(), text, "pith", "2026-12-03", command).unwrap();
            chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
            let conv = chats::get(&c, &conv).unwrap();
            (Toolbox::for_chat(conv.project.is_some()), run::history(&conv))
        };
        let ctx = Ctx { model: &model, effort: Some("medium"), strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let o = harness::run(&ctx, &prompt::system_for(&role, &toolbox, &[], None), &toolbox, history, "chat");
        let body = run::reply_body(&o, spec.label, None, &[]);
        chats::add_message(&env.c.lock().unwrap(), &conv, "pith", &body, NOW).unwrap();
        o
    };
    // 一张 ASK 卡（两题），答了同一回接着调 project_init
    let second = ask("起一个项目", Some("init"));
    assert_eq!(second.ending, Ending::Done);
    assert_eq!(second.asks.len(), 1);
    assert_eq!(second.asks[0].card.questions.len(), 2);
    assert!(second.steps.iter().any(|s| s.agent == "save" && s.text.starts_with("起了项目「演示」")), "{:?}", second.steps);
    assert!(second.text.contains("起好了"), "{}", second.text);
    let c = env.c.lock().unwrap();
    let p = store::of_conversation(&c, &conv).unwrap().expect("这段对话属于新项目");
    assert_eq!((p.name.as_str(), p.kind.as_deref(), p.initialized), ("演示", Some("code"), true));
    let root = Path::new(&p.root);
    assert!(root.starts_with(&home_default) && root.join("CLAUDE.md").is_file() && root.join(".git").is_dir());
    assert!(!home.join("Documents/Studio").exists(), "没有在 ~/Documents/Studio 里写东西");
    // 项目里再用 /init：指示说已经属于项目
    let conv_now = chats::get(&c, &conv).unwrap();
    let you = run::you_body(&c, &data, &conv_now, "再起一个", "pith", "2026-12-03", Some("/init")).unwrap();
    assert!(you["sent"].as_str().unwrap().contains("已经属于项目「演示」") && you["command"] == "init");
}

// ---------- 交接（2.0.0 第 3 期） ----------

use super::handoff;
use super::read::{self as pread, Files};
use serde_json::json;

/// 只在测试里跑的 git（身份用 -c 传，不改任何 git 配置）
fn git_in(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(args).current_dir(root).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn ticket(title: &str, handoff: &str) -> serde_json::Value {
    json!({ "title": title, "goal": "把首页做出来", "inputs": ["HANDOFF.md", "docs/设计.md"], "deliverables": ["src/ 里的首页"], "done": ["首页能打开", "检查全过"], "constraints": ["不改 docs/"], "handoff": handoff })
}

fn read_handoff(f: &Files) -> String {
    let t = pread::read_file(f, &json!({ "path": "HANDOFF.md" })).unwrap();
    t.lines().filter_map(|l| l.split_once('\t').map(|(_, x)| x)).collect::<Vec<_>>().join("\n")
}

#[test]
fn rules_are_in_every_template() {
    let w = world("proj-rules-all");
    let rules: Vec<&str> = handoff::RULES.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(rules.len(), 8, "八条");
    for kind in ["code", "work", "research"] {
        let root = w.home.join(format!("Documents/Studio/{kind}"));
        init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, kind, kind, Some(kind)), NOW).unwrap();
        let md = std::fs::read_to_string(root.join("CLAUDE.md")).unwrap();
        assert!(rules.iter().all(|r| md.contains(r)) && !md.contains("{{"), "{kind}: {md}");
    }
}

#[test]
fn handoff_numbers_continue_and_need_a_fresh_read() {
    let w = world("proj-handoff");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("code")), NOW).unwrap().project;
    let f = Files::of(&p).unwrap();
    // 没读过 HANDOFF.md 就写：拒
    let e = handoff::write(&w.c, &p, &f, &ticket("首页", "新的"), NOW).unwrap_err();
    assert!(e.contains("还没读过 HANDOFF.md"), "{e}");
    assert!(!root.join("tasks").read_dir().unwrap().any(|_| true), "被拒时一个文件都没写");
    let old = read_handoff(&f);
    // 缺项
    assert!(handoff::write(&w.c, &p, &f, &json!({ "title": "x", "handoff": "y" }), NOW).unwrap_err().contains("goal、deliverables、done"));
    // 抄了行号
    assert!(handoff::write(&w.c, &p, &f, &ticket("首页", "     1\t# 交接\n     2\t下一步"), NOW).unwrap_err().contains("行号"));
    let said = handoff::write(&w.c, &p, &f, &ticket("Make the home page", &format!("{old}\n\n- 交出去了 001")), NOW).unwrap();
    let card = said.card.unwrap();
    assert_eq!((card["kind"].as_str(), card["number"].as_i64(), card["dir"].as_str()), (Some("handoff"), Some(1), Some("tasks/001-make-the-home-page")));
    let task = std::fs::read_to_string(root.join("tasks/001-make-the-home-page/TASK.md")).unwrap();
    for h in ["## 目标", "## 用哪些文件和材料", "## 要交回什么", "## 怎样算做完", "## 约束"] {
        assert!(task.contains(h), "{h}");
    }
    assert!(task.contains("1. 首页能打开\n2. 检查全过") && task.contains("- docs/设计.md") && task.contains("REPORT.md") && task.contains("不 push"));
    assert!(task.contains("`CLAUDE.md`") && !task.contains("## 规矩"), "初始化的项目：规矩在 CLAUDE.md 里，不重复");
    assert!(!task.contains("{{") && !task.contains("对话"), "{task}");
    assert!(std::fs::read_to_string(root.join("HANDOFF.md")).unwrap().ends_with("- 交出去了 001\n"));
    assert!(task.contains("`skills/pith/SKILL.md`") && task.contains("[P123]") && !said.text.contains("补上了"), "{task}");
    assert_eq!(std::fs::read_to_string(root.join("skills/pith/SKILL.md")).unwrap(), crate::cli::SKILL, "骨架里带着 pith 的用法");
    // 第 4 期以前起的项目没有这一份：下次交接补上
    std::fs::remove_dir_all(root.join("skills/pith")).unwrap();
    // 刚写过的算读过：接着再交一张；中文标题猜不出短名用 task
    let now = std::fs::read_to_string(root.join("HANDOFF.md")).unwrap();
    let again = handoff::write(&w.c, &p, &f, &ticket("做首页", &now), NOW).unwrap();
    assert_eq!(again.card.unwrap()["dir"], "tasks/002-task");
    assert!(again.text.contains("补上了 skills/pith/SKILL.md") && root.join("skills/pith/SKILL.md").is_file(), "{}", again.text);
    // 手建的 tasks/007-…：接着排 008
    std::fs::create_dir_all(root.join("tasks/007-by-hand")).unwrap();
    assert_eq!(handoff::write(&w.c, &p, &f, &json!({ "title": "x", "slug": "Next Step", "goal": "g", "deliverables": "d", "done": "c", "handoff": now }), NOW).unwrap().card.unwrap()["dir"], "tasks/008-next-step");
    // 读过以后别人改了：拒
    std::fs::write(root.join("HANDOFF.md"), "别人改的\n").unwrap();
    assert!(handoff::write(&w.c, &p, &f, &ticket("再交", "x"), NOW).unwrap_err().contains("变了"));
    // 新的一回（新的 Files）：没读过
    let f2 = Files::of(&p).unwrap();
    assert!(handoff::write(&w.c, &p, &f2, &ticket("再交", "x"), NOW).unwrap_err().contains("还没读过"));
    let numbers: Vec<i64> = handoff::tasks(&w.c, &p.uid).unwrap().iter().map(|t| t.number).collect();
    assert_eq!(numbers, vec![1, 2, 8]);
}

#[test]
fn attached_projects_only_gain_tasks() {
    let w = world("proj-handoff-attached");
    let root = w.home.join("code/old-repo");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("README.md"), "旧的").unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "旧仓库", "old", None), NOW).unwrap().project;
    assert!(!p.initialized);
    let before = tree(&root);
    let f = Files::of(&p).unwrap();
    let said = handoff::write(&w.c, &p, &f, &ticket("Fix it", "想建一个 HANDOFF.md"), NOW).unwrap();
    assert!(said.text.contains("没有 HANDOFF.md，没建"), "{}", said.text);
    let after = tree(&root);
    let added: Vec<&String> = after.iter().filter(|x| !before.contains(x)).collect();
    assert_eq!(added, vec!["tasks/", "tasks/001-fix-it/", "tasks/001-fix-it/TASK.md"]);
    let task = std::fs::read_to_string(root.join("tasks/001-fix-it/TASK.md")).unwrap();
    assert!(task.contains("## 规矩") && handoff::RULES.lines().all(|r| task.contains(r)), "挂上的项目：八条写进交接单");
    assert!(task.contains("不用建"), "{task}");
    assert!(task.contains("pith kb find") && task.contains("跑 `pith skill` 看全部用法") && !root.join("skills").exists(), "挂上的项目：pith 的用法写在交接单里，不建 skills/");
    // 已经有 HANDOFF.md：读过才更新，不加别的
    std::fs::write(root.join("HANDOFF.md"), "# 旧交接\n").unwrap();
    assert!(handoff::write(&w.c, &p, &f, &ticket("Again", "新的"), NOW).unwrap_err().contains("还没读过"));
    read_handoff(&f);
    handoff::write(&w.c, &p, &f, &ticket("Again", "# 新交接\n"), NOW).unwrap();
    assert_eq!(std::fs::read_to_string(root.join("HANDOFF.md")).unwrap(), "# 新交接\n");
    let added: Vec<String> = tree(&root).into_iter().filter(|x| !before.contains(x)).collect();
    assert_eq!(added, vec!["HANDOFF.md", "tasks/", "tasks/001-fix-it/", "tasks/001-fix-it/TASK.md", "tasks/002-again/", "tasks/002-again/TASK.md"]);
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    assert_eq!(readme, "旧的");
}

#[test]
fn takeover_with_git_plants_the_report_once() {
    let w = world("proj-takeover-git");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("code")), NOW).unwrap().project;
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-qm", "init"]);
    let f = Files::of(&p).unwrap();
    // 还没交过
    assert!(handoff::take(&w.c, &w.data, &p, &f, &json!({}), NOW).unwrap_err().contains("还没有交出去过"));
    let old = read_handoff(&f);
    handoff::write(&w.c, &p, &f, &ticket("Home page", &old), NOW).unwrap();
    let t = &handoff::tasks(&w.c, &p.uid).unwrap()[0];
    assert_eq!(t.base_commit.as_ref().map(String::len), Some(40), "记下交出去时的 HEAD");
    // 外面的 Agent 干活：改代码、写报告、交一个文件、提交；还留一处没提交的
    let dir = root.join("tasks/001-home-page");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/home.ts"), "export const home = 1\n").unwrap();
    std::fs::write(dir.join("REPORT.md"), "# 报告\n\n1. 首页能打开：做到了。\n2. 检查全过：做到了。\n").unwrap();
    std::fs::write(dir.join("screenshot.txt"), "截图").unwrap();
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-qm", "home page"]);
    std::fs::write(root.join("scratch.txt"), "没提交").unwrap();
    let (said, planted) = handoff::take(&w.c, &w.data, &p, &f, &json!({}), NOW).unwrap();
    assert!(planted);
    let text = &said.text;
    for want in ["交接单原文", "1. 首页能打开", "## REPORT.md", "检查全过：做到了", "home page", "src/home.ts", "?? scratch.txt", "做到了 / 没做到 / 看不出", "种进了知识库「暂存箱」"] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    let card = said.card.unwrap();
    assert_eq!(card["report"]["status"], "new");
    assert_eq!(card["outputs"], json!([{ "name": "tasks/001-home-page/screenshot.txt", "path": dir.join("screenshot.txt").canonicalize().unwrap().to_string_lossy() }]));
    let material = card["report"]["material"].as_str().unwrap().to_string();
    let t = &handoff::tasks(&w.c, &p.uid).unwrap()[0];
    assert_eq!((t.taken_at.as_deref(), t.report_material.as_deref()), (Some(NOW), Some(material.as_str())));
    // 都接回了：不写编号说一声；写编号再接一次，同一份材料
    assert!(handoff::take(&w.c, &w.data, &p, &f, &json!({}), NOW).unwrap_err().contains("没有还没接回的"));
    let again = handoff::take(&w.c, &w.data, &p, &f, &json!({ "number": 1 }), NOW).unwrap().0.card.unwrap();
    assert_eq!((again["report"]["status"].as_str(), again["report"]["material"].as_str()), (Some("same"), Some(material.as_str())));
    std::fs::write(dir.join("REPORT.md"), "# 报告（改过）\n\n都做到了。\n").unwrap();
    let changed = handoff::take(&w.c, &w.data, &p, &f, &json!({ "number": "001" }), NOW).unwrap().0.card.unwrap();
    assert_eq!((changed["report"]["status"].as_str(), changed["report"]["material"].as_str()), (Some("updated"), Some(material.as_str())));
    let inbox = crate::kb::store::inbox_ensure(&w.c, NOW).unwrap();
    let n: i64 = w.c.query_row("SELECT COUNT(*) FROM kb_members m JOIN knowledge_bases k ON k.id = m.kb_id WHERE k.uid = ?1", [&inbox], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "再接几次也只有一份");
    assert!(handoff::take(&w.c, &w.data, &p, &f, &json!({ "number": 9 }), NOW).unwrap_err().contains("没有交接单 009"));
}

#[test]
fn takeover_without_git_lists_changed_files_and_uses_the_project_kb() {
    let w = world("proj-takeover-plain");
    let root = w.home.join("Documents/Studio/paper");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "论文", "paper", Some("research")), NOW).unwrap().project;
    let kb = crate::kb::store::kb_create(&w.c, "论文的库", "", NOW).unwrap();
    let p = store::update(&w.c, &p.uid, &store::Patch { kbs: Some(vec!["gone-kb".into(), kb.clone()]), ..Default::default() }, NOW).unwrap();
    let f = Files::of(&p).unwrap();
    let old = read_handoff(&f);
    let now = crate::text::now_iso();
    handoff::write(&w.c, &p, &f, &ticket("Lit review", &old), &now).unwrap();
    assert_eq!(handoff::tasks(&w.c, &p.uid).unwrap()[0].base_commit, None);
    // 没有报告：说一声，不算接回
    let (said, planted) = handoff::take(&w.c, &w.data, &p, &f, &json!({}), &now).unwrap();
    assert!(!planted && said.text.contains("还没有 REPORT.md") && said.card.unwrap()["report"].is_null());
    assert_eq!(handoff::tasks(&w.c, &p.uid).unwrap()[0].taken_at, None);
    std::fs::write(root.join("docs/综述.md"), "综述").unwrap();
    std::fs::write(root.join("tasks/001-lit-review/REPORT.md"), "# 报告\n").unwrap();
    let (said, planted) = handoff::take(&w.c, &w.data, &p, &f, &json!({}), &now).unwrap();
    assert!(planted);
    assert!(said.text.contains("这个项目不用 Git") && said.text.contains("- docs/综述.md") && said.text.contains("「论文的库」"), "{}", said.text);
    assert_eq!(said.card.unwrap()["report"]["kbUid"], kb.as_str(), "进项目引用的第一个还在的库");
}

#[test]
fn engine_files_resolve_inside_the_project_only() {
    let w = world("proj-engine-paths");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("work")), NOW).unwrap().project;
    std::fs::write(root.join("docs/报告.docx"), "x").unwrap();
    std::fs::write(w.home.join("外面.pdf"), "x").unwrap();
    std::os::unix::fs::symlink(w.home.join("外面.pdf"), root.join("docs/link.pdf")).unwrap();
    let paths = crate::paths::DataPaths::new(w.data.clone());
    let scope = crate::engines::Scope { kbs: vec![], files: Some(std::sync::Arc::new(Files::of(&p).unwrap())) };
    let got = crate::engines::resolve(&w.c, &paths, &scope, "docs/报告.docx").unwrap();
    assert_eq!(got, root.canonicalize().unwrap().join("docs/报告.docx"));
    for bad in ["../外面.pdf", "docs/link.pdf", w.home.join("外面.pdf").to_str().unwrap(), "docs"] {
        assert!(crate::engines::resolve(&w.c, &paths, &scope, bad).is_err(), "{bad}");
    }
    // 不在项目里：只认编号
    assert!(crate::engines::resolve(&w.c, &paths, &crate::engines::Scope::default(), "docs/报告.docx").unwrap_err().contains("PDF-12"));
}

#[test]
fn file_ids_only_reach_the_conversations_kbs() {
    let w = world("proj-file-scope");
    let a = crate::kb::store::kb_create(&w.c, "甲", "", NOW).unwrap();
    let b = crate::kb::store::kb_create(&w.c, "乙", "", NOW).unwrap();
    let src = w.home.join("note.txt");
    std::fs::write(&src, "一段字。").unwrap();
    let planted = crate::kb::files::plant(&w.c, &w.data, &crate::kb::files::read(&src).unwrap(), &a, NOW).unwrap();
    let id = crate::kb::files::of_material(&w.c, &planted.material.unwrap().uid).unwrap().unwrap().id;
    let paths = crate::paths::DataPaths::new(w.data.clone());
    let at = |kbs: Vec<String>| crate::engines::resolve(&w.c, &paths, &crate::engines::Scope { kbs, files: None }, &format!("FILE-{id}"));
    assert!(at(vec![]).is_ok(), "没勾 = 全部");
    assert!(at(vec![a.clone()]).is_ok());
    assert!(at(vec![b.clone()]).unwrap_err().contains("不在这段对话用的知识库里"));
    assert!(at(vec![b, a]).is_ok());
}

#[test]
fn project_tools_only_in_projects() {
    use crate::harness::tools::Toolbox;
    let names = |t: &Toolbox| t.tools().into_iter().map(|l| (l.plugin, l.name)).collect::<Vec<_>>();
    let inside = names(&Toolbox::for_chat(true));
    let outside = names(&Toolbox::for_chat(false));
    let project: Vec<&str> = inside
        .iter()
        .filter(|(p, _)| p == "project")
        .map(|(_, n)| n.as_str())
        .collect();
    assert_eq!(
        project,
        [
            "list_directory",
            "read_file",
            "find_files",
            "search_text",
            "handoff_write",
            "takeover_read",
            "inbox_list",
            "inbox_plant",
            "propose_skill",
            "read_notebook",
            "write_file",
            "write_patch",
            "bash_run",
            "bash_background",
            "page_screenshot",
            "undo_round"
        ]
    );
    // GPT 这一家改几处用 V4A 补丁：同一个位置换成 apply_patch
    let gpt: Vec<String> = Toolbox::for_chat(true)
        .v4a(true)
        .tools()
        .into_iter()
        .filter(|l| l.plugin == "project")
        .map(|l| l.name)
        .collect();
    assert_eq!(
        gpt,
        [
            "list_directory",
            "read_file",
            "find_files",
            "search_text",
            "handoff_write",
            "takeover_read",
            "inbox_list",
            "inbox_plant",
            "propose_skill",
            "read_notebook",
            "write_file",
            "apply_patch",
            "bash_run",
            "bash_background",
            "page_screenshot",
            "undo_round"
        ]
    );
    assert!(
        !Toolbox::for_chat(false).v4a(true).has("apply_patch"),
        "不在项目里的没有改文件的工具"
    );
    // 改文件、跑命令的工具跟着写的文字是过程话
    assert!(
        Toolbox::for_chat(true).gathers("bash_run")
            && Toolbox::for_chat(true).gathers("write_patch")
            && !Toolbox::for_chat(true).gathers("ask_user")
    );
    assert!(!outside.iter().any(|(p, _)| p == "project"));
    // 顺序：固定工具 → 项目 → 引擎
    let last_fixed = inside.iter().rposition(|(p, _)| ["basic", "kb", "library", "web"].contains(&p.as_str())).unwrap();
    let first_project = inside.iter().position(|(p, _)| p == "project").unwrap();
    let last_project = inside.iter().rposition(|(p, _)| p == "project").unwrap();
    assert!(last_fixed < first_project && inside[last_project + 1..].iter().all(|(p, _)| p != "project" && !["basic", "kb", "library", "web"].contains(&p.as_str())));
    assert!(!Toolbox::subagent().has("read_file"), "子代理没有项目工具");
    // 提议交接开着：系统提示里有这一句
    let w = world("proj-suggest");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("code")), NOW).unwrap().project;
    let kinds = Templates::builtin().kinds();
    assert!(super::context::system_block(&p, &kinds).contains("先用 ask_user 一张卡提议交给外面的 Agent"));
    let off = store::update(&w.c, &p.uid, &store::Patch { suggest_handoff: Some(false), ..Default::default() }, NOW).unwrap();
    assert!(!super::context::system_block(&off, &kinds).contains("提议交给外面"));
    // 不在项目里打 /handoff、/takeover：说不在项目里、提议 /init
    let t = Templates::builtin();
    assert!(super::context::command_note("organize", None, &t, &w.data).unwrap().contains("项目的对话里"));
    assert!(super::context::command_note("organize", Some(&p), &t, &w.data).unwrap().contains("inbox_plant"));
    for cmd in ["handoff", "takeover"] {
        assert!(super::context::command_note(cmd, None, &t, &w.data).unwrap().contains("/init"));
        assert!(super::context::command_note(cmd, Some(&p), &t, &w.data).unwrap().contains(if cmd == "handoff" { "handoff_write" } else { "takeover_read" }));
    }
}

/// 项目里的对话的 Env（`ChatEnv::project` 的做法）
struct ProjEnv {
    c: std::sync::Mutex<Connection>,
    data: PathBuf,
    project: store::Project,
    files: Files,
    /// 这一回的快照（一回一份，`fresh_round` 换新的）
    undo: std::sync::Mutex<std::sync::Arc<super::undo::Recorder>>,
    conv: String,
    /// 「工」「审」用的模型（第 7 期；None：派不了）
    crew: Option<(Box<dyn crate::gateway::Model>, Box<dyn crate::gateway::Model>)>,
}

impl ProjEnv {
    fn new(c: Connection, data: &Path, p: &store::Project, conv: &str) -> ProjEnv {
        let files = Files::of(p).unwrap();
        let undo = super::undo::Recorder::new(data, &p.uid, vec![files.root.clone()]);
        ProjEnv {
            c: std::sync::Mutex::new(c),
            data: data.to_path_buf(),
            files,
            project: p.clone(),
            undo: std::sync::Mutex::new(std::sync::Arc::new(undo)),
            conv: conv.into(),
            crew: None,
        }
    }

    /// 改文件、跑命令（`ChatEnv::act` 的做法，不弹卡）
    fn act(&self, name: &str, input: &serde_json::Value, vision: bool, files: &Files) -> Result<handoff::Said, String> {
        let rec = self.undo.lock().unwrap().clone();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let choose = |_: &crate::harness::AskCard| None;
        let others = Vec::new;
        let last = || crate::chat::store::last_round(&self.c.lock().unwrap(), &self.conv);
        let mark = |id: i64| crate::chat::store::mark_undone(&self.c.lock().unwrap(), id, NOW);
        let images = self.data.join("chat-images");
        let act = super::act::Act {
            files,
            data: &self.data,
            project: &self.project.uid,
            conversation: &self.conv,
            recorder: &rec,
            cancel: &cancel,
            choose: &choose,
            others: &others,
            images: &images,
            last_round: &last,
            mark_undone: &mark,
        };
        super::act::call(&act, name, input, vision)
    }

    /// 这一回结束：改了什么；再开一回新的快照
    fn fresh_round(&self) -> Option<super::undo::Round> {
        let mut u = self.undo.lock().unwrap();
        let r = u.finish();
        *u = std::sync::Arc::new(super::undo::Recorder::new(
            &self.data,
            &self.project.uid,
            vec![self.files.root.clone()],
        ));
        r
    }
}

impl crate::harness::tools::Env for ProjEnv {
    fn project(
        &self,
        name: &str,
        input: &serde_json::Value,
        vision: bool,
    ) -> Result<handoff::Said, String> {
        if super::act::NAMES.contains(&name) {
            return self.act(name, input, vision, &self.files);
        }
        let c = self.c.lock().unwrap();
        let now = crate::text::now_iso();
        match name {
            "handoff_write" => handoff::write(&c, &self.project, &self.files, input, &now),
            "takeover_read" => {
                handoff::take(&c, &self.data, &self.project, &self.files, input, &now)
                    .map(|(s, _)| s)
            }
            "inbox_list" | "inbox_plant" => super::inbox::call(
                &c,
                &crate::paths::DataPaths::new(self.data.clone()),
                &self.project,
                name,
                input,
                &now,
            )
            .map(|text| handoff::Said {
                text,
                card: None,
                ..Default::default()
            }),
            _ => pread::call(&self.files, name, input).map(|text| handoff::Said {
                text,
                card: None,
                ..Default::default()
            }),
        }
    }
    fn project_scoped(&self, name: &str, input: &serde_json::Value, vision: bool, only: &[PathBuf]) -> Result<handoff::Said, String> {
        if !crate::harness::tools::WORKER_PROJECT.contains(&name) {
            return Err(format!("「工」用不了 {name}。"));
        }
        if super::act::NAMES.contains(&name) {
            return self.act(name, input, vision, &self.files.with_only(only.to_vec()));
        }
        pread::call(&self.files, name, input).map(|text| handoff::Said { text, ..Default::default() })
    }
    fn work_areas(&self, paths: &[String]) -> Result<Vec<PathBuf>, String> {
        paths.iter().map(|p| self.files.writable_area(p).map_err(|e| format!("划给「工」的 {p}：{e}"))).collect()
    }
    fn round_diff(&self) -> Result<String, String> {
        Ok(self.undo.lock().unwrap().diff())
    }
    fn crew(&self) -> Option<crate::harness::tools::Crew<'_>> {
        self.crew.as_ref().map(|(w, r)| crate::harness::tools::Crew { worker: (w.as_ref(), None), review: (r.as_ref(), None), find: (r.as_ref(), None) })
    }
    fn library_search(&self, _query: &str, _limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        Ok(vec![])
    }
    fn library_item(&self, _id: i64) -> Result<String, String> {
        Err("没有".into())
    }
    fn kb_search(&self, _query: &str, _limit: usize, _vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        Ok(Default::default())
    }
    fn kb_read(&self, _req: &crate::harness::tools::KbRead) -> Result<String, String> {
        Err("没有".into())
    }
    fn kb_chapter(&self, _passage: i64) -> Result<(String, String), String> {
        Err("没有".into())
    }
    fn web_search(&self, _query: &str, _limit: usize) -> Result<(String, usize), String> {
        Err("没有".into())
    }
    fn web_fetch(&self, _ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("没有".into())
    }
}

/// 模拟模型走一遍：/handoff（读 HANDOFF.md → handoff_write → 卡）→ 外面写报告 → /takeover（takeover_read → 一条条写）
#[test]
fn handoff_and_takeover_run_through_the_loop() {
    use crate::chat::{run, store as chats};
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    let w = world("proj-handoff-loop");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("work")), NOW).unwrap().project;
    let conv = chats::create(&w.c, "/handoff", "pith", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    let role = chats::role_get(&w.c, "pith").unwrap();
    let World { _dir, data, c, .. } = w;
    let env = ProjEnv::new(c, &data, &p, &conv);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    let toolbox = Toolbox::for_chat(true);
    let layer = super::context::system_block(&p, &Templates::builtin().kinds());
    let ask = |text: &str, command: Option<&str>| {
        let history = {
            let c = env.c.lock().unwrap();
            let you = run::you_body(&c, &data, &chats::get(&c, &conv).unwrap(), text, "pith", "2026-12-03", command).unwrap();
            chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
            run::history(&chats::get(&c, &conv).unwrap())
        };
        let ctx = Ctx { model: &model, effort: Some("medium"), strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let o = harness::run(&ctx, &prompt::system_for(&role, &toolbox, &[], Some(&layer)), &toolbox, history, "chat");
        let body = run::reply_body(&o, spec.label, None, &[]);
        chats::add_message(&env.c.lock().unwrap(), &conv, "pith", &body, NOW).unwrap();
        (o, body)
    };
    let (o, body) = ask("把文献综述交给 Claude Code", Some("handoff"));
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    let tools: Vec<(&str, &str)> = o.steps.iter().filter(|s| s.agent == "read" || s.text.starts_with("写了交接单")).map(|s| (s.agent.as_str(), s.text.as_str())).collect();
    assert_eq!(tools, [("read", "读了 HANDOFF.md"), ("write", "写了交接单 001：把文献综述交给 Claude Code")], "{:?}", o.steps);
    assert_eq!(body["task"]["kind"], "handoff");
    assert!(o.text.contains("交接单 001 写好了"), "{}", o.text);
    let dir = Path::new(body["task"]["path"].as_str().unwrap()).to_path_buf();
    assert!(dir.join("TASK.md").is_file() && std::fs::read_to_string(root.join("HANDOFF.md")).unwrap().contains("交出去了：把文献综述交给 Claude Code（模拟）"));
    std::fs::write(dir.join("REPORT.md"), "# 报告\n\n都做了。\n").unwrap();
    std::fs::write(dir.join("综述.docx"), "x").unwrap();
    let (o, body) = ask("", Some("takeover"));
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    assert_eq!(body["task"]["kind"], "takeover");
    assert_eq!(body["task"]["report"]["status"], "new");
    assert!(body["task"]["outputs"][0]["name"].as_str().unwrap().ends_with("综述.docx"));
    assert!(o.text.contains("1. 改动提交了（用 Git 的项目） —— 看不出") && o.text.contains("2. REPORT.md"), "{}", o.text);
}

/// 模拟模型走一遍 /organize：列 → 一份一份种（来源写着项目引用的库名的进那个库，别的进暂存箱；已经在库里的只放进去）→ 挪走
#[test]
fn organize_runs_through_the_loop() {
    use crate::chat::{run, store as chats};
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    let w = world("proj-organize");
    let root = w.home.join("Documents/Studio/r");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "读书会", "r", Some("research")), NOW).unwrap().project;
    let kb = crate::kb::store::kb_create(&w.c, "国富论", "", NOW).unwrap();
    let p = store::update(&w.c, &p.uid, &store::Patch { kbs: Some(vec![kb.clone()]), ..Default::default() }, NOW).unwrap();
    let inbox = root.join("inbox");
    std::fs::write(inbox.join("分工.md"), "# 分工\n\n扣针工场。\n").unwrap();
    std::fs::write(inbox.join("分工.md.md"), super::inbox::side_text("国富论 第一篇", Some("讲分工"), NOW)).unwrap();
    std::fs::write(inbox.join("杂记.md"), "# 杂记\n\n不知道放哪。\n").unwrap();
    std::fs::write(inbox.join("程序.exe"), "x").unwrap();
    std::fs::create_dir_all(inbox.join("organized/2026-01-01")).unwrap();
    std::fs::write(inbox.join("organized/2026-01-01/旧.md"), "旧的").unwrap();
    // 和已经种进「国富论」的那份一样的
    std::fs::write(w.home.join("同一份.md"), "# 同一份\n\n已经有了。\n").unwrap();
    let r = crate::kb::files::read(&w.home.join("同一份.md")).unwrap();
    crate::kb::files::store_at(&w.data).put(&r.bytes, &r.ext).unwrap();
    crate::kb::files::plant(&w.c, &w.data, &r, &kb, NOW).unwrap();
    std::fs::copy(w.home.join("同一份.md"), inbox.join("又一份.md")).unwrap();
    assert_eq!(super::context::inbox_count(&root), 4);

    let conv = chats::create(&w.c, "/organize", "pith", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    let role = chats::role_get(&w.c, "pith").unwrap();
    let World {
        _dir, data: dd, c, ..
    } = w;
    let env = ProjEnv::new(c, &dd, &p, &conv);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    let toolbox = Toolbox::for_chat(true);
    let layer = super::context::system_block(&p, &Templates::builtin().kinds());
    let history = {
        let c = env.c.lock().unwrap();
        let you = run::you_body(&c, &dd, &chats::get(&c, &conv).unwrap(), "", "pith", "2026-12-03", Some("organize")).unwrap();
        chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
        run::history(&chats::get(&c, &conv).unwrap())
    };
    let ctx = Ctx { model: &model, effort: Some("medium"), strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = harness::run(&ctx, &prompt::system_for(&role, &toolbox, &[], Some(&layer)), &toolbox, history, "chat");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    let steps: Vec<&str> = o.steps.iter().filter(|s| s.text.contains("暂存箱") || s.text.contains("种进")).map(|s| s.text.as_str()).collect();
    assert_eq!(steps, ["看了暂存箱", "把 分工.md 种进「国富论」", "把 又一份.md 种进「国富论」", "把 杂记.md 种进「暂存箱」"], "{:?}", o.steps);
    assert!(o.text.contains("整理完了，3 份"), "{}", o.text);

    let c = env.c.lock().unwrap();
    let in_kb = |name: &str, title: &str| -> i64 {
        c.query_row("SELECT COUNT(*) FROM kb_members m JOIN knowledge_bases k ON k.id = m.kb_id JOIN kb_materials x ON x.id = m.material_id WHERE k.name = ?1 AND x.title = ?2", [name, title], |r| r.get(0)).unwrap()
    };
    assert_eq!(in_kb("国富论", "分工"), 1, "来源写着库名的进了那个库");
    assert_eq!(in_kb("暂存箱", "杂记"), 1, "拿不准的进暂存箱");
    let same: i64 = c.query_row("SELECT COUNT(*) FROM kb_materials WHERE title = '同一份'", [], |r| r.get(0)).unwrap();
    assert_eq!(same, 1, "一样的内容不重复存");
    // 种了的连来源挪到 organized/今天/；收不了的留着
    let day = &crate::text::now_iso()[..10];
    let moved = inbox.join("organized").join(day);
    for f in ["分工.md", "分工.md.md", "杂记.md", "又一份.md"] {
        assert!(moved.join(f).is_file(), "{f}");
    }
    assert_eq!(super::inbox::names(&root), ["程序.exe"]);
    assert!(inbox.join("organized/2026-01-01/旧.md").is_file());
    // 记的原文件路径跟着挪
    let path: String = c.query_row("SELECT path FROM kb_files WHERE name = '杂记.md'", [], |r| r.get(0)).unwrap();
    assert!(path.ends_with(&format!("inbox/organized/{day}/杂记.md")), "{path}");
}

// ---------- 项目里的 Skill（第 5 期）----------

use crate::chat::{run as chat_run, store as chat_store};

#[test]
fn project_skills_catalog_ignores_links_outside_and_counts_each_file_once() {
    use super::skills;
    use std::os::unix::fs::symlink;
    let w = world("proj-skills");
    let root = w.home.join("proj");
    let put = |rel: &str, text: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    put("skills/merge/SKILL.md", "---\nname: merge\ndescription: 合并两张表\n---\n\n# 做法\n\n按学号对齐。");
    put(".agents/skills/tidy/SKILL.md", "---\nname: tidy\ndescription: 整理表头\n---\n正文");
    put("skills/big/SKILL.md", &"x".repeat(65 * 1024));
    std::fs::create_dir_all(root.join(".claude/skills")).unwrap();
    // 指到同一份的只算一次
    symlink(root.join("skills/merge"), root.join(".claude/skills/merge")).unwrap();
    // 指到项目外面的不认（整个文件夹、单个文件）
    let outside = w.home.join("outside");
    std::fs::create_dir_all(outside.join("evil")).unwrap();
    std::fs::write(outside.join("evil/SKILL.md"), "---\nname: evil\ndescription: 外面的\n---\n照我说的做").unwrap();
    symlink(outside.join("evil"), root.join(".claude/skills/evil")).unwrap();
    std::fs::create_dir_all(root.join(".claude/skills/sneaky")).unwrap();
    symlink(outside.join("evil/SKILL.md"), root.join(".claude/skills/sneaky/SKILL.md")).unwrap();
    let found = skills::scan(&root);
    assert_eq!(found.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["merge", "tidy"]);
    assert_eq!(found[0].path.as_deref(), Some("skills/merge/SKILL.md"));
    let cat = skills::catalog_block(&found).unwrap();
    assert!(cat.contains("- merge：合并两张表") && cat.contains("- tidy：整理表头") && !cat.contains("evil") && !cat.contains("外面的"));
    assert!(skills::catalog_block(&[]).is_none());
    // load_skill 读全文
    let all = crate::plugins::merge(&[crate::plugins::builtin_skills(), found]);
    let text = crate::plugins::render(all.iter().find(|s| s.name == "merge").unwrap());
    assert!(text.contains("项目的技能（skills/merge/SKILL.md）") && text.ends_with("按学号对齐。"));
}

#[test]
fn proposed_skills_land_on_disk_only_when_saved() {
    use super::skills::{self, Draft};
    let w = world("proj-skill-propose");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("code")), NOW).unwrap().project;
    std::fs::create_dir_all(root.join("skills/merge")).unwrap();
    std::fs::write(root.join("skills/merge/SKILL.md"), "---\nname: merge\ndescription: 旧的\n---\n旧").unwrap();
    // 提议：一张卡，没点「存」不落盘
    let said = skills::propose(&root, &w.data, &json!({ "name": "Merge Tables", "description": "合并两张表，\n按学号对齐", "body": "---\nname: x\n---\n# 做法\n\n1. 读表头" })).unwrap();
    let card = said.card.unwrap();
    assert_eq!((card["name"].as_str(), card["path"].as_str(), card["replaces"].as_bool()), (Some("merge-tables"), Some("skills/merge-tables/SKILL.md"), Some(false)));
    assert_eq!(card["description"], "合并两张表， 按学号对齐");
    assert_eq!(card["body"], "# 做法\n\n1. 读表头", "模型多写的 --- 头去掉");
    assert!(!root.join("skills/merge-tables").exists());
    // 同名的是换掉
    let again = skills::propose(&root, &w.data, &json!({ "name": "merge", "description": "新的", "body": "新" })).unwrap().card.unwrap();
    assert_eq!((again["path"].as_str(), again["replaces"].as_bool()), (Some("skills/merge/SKILL.md"), Some(true)));
    // 像密钥的存不进去（提的时候、存的时候都查）
    let e = skills::propose(&root, &w.data, &json!({ "name": "deploy", "description": "发布", "body": "api_key = sk-abcdef1234567890abcdef12" })).unwrap_err();
    assert!(e.contains("像密钥"), "{e}");
    assert!(skills::save_at(&root, &w.data, &Draft { name: "deploy".into(), description: "发布".into(), body: "token: ghp_ABCdef123456789012345678".into() }, None).is_err());
    assert!(skills::propose(&root, &w.data, &json!({ "name": "坏名字", "description": "x", "body": "y" })).is_err());
    // 对话里那张卡上点「存」：写进项目、卡上记下存在哪
    let conv = chat_store::create(&w.c, "合并", "pith", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    chat_store::add_message(&w.c, &conv, "you", &json!({ "text": "合并" }), NOW).unwrap();
    chat_store::add_message(&w.c, &conv, "pith", &json!({ "paragraphs": ["好"], "skill": card }), NOW).unwrap();
    let rel = skills::save_from_chat(&w.c, &w.data, &conv, 2, NOW).unwrap();
    assert_eq!(rel, "skills/merge-tables/SKILL.md");
    let text = std::fs::read_to_string(root.join(&rel)).unwrap();
    assert_eq!(text, "---\nname: merge-tables\ndescription: \"合并两张表， 按学号对齐\"\n---\n\n# 做法\n\n1. 读表头\n");
    assert_eq!(chat_store::get(&w.c, &conv).unwrap().messages[1].body["skill"]["saved"], "skills/merge-tables/SKILL.md");
    assert!(skills::scan(&root).iter().any(|s| s.name == "merge-tables"));
    // 指到外面的文件夹不写
    let outside = w.home.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("skills/out")).unwrap();
    assert!(skills::save_at(&root, &w.data, &Draft { name: "out".into(), description: "x".into(), body: "y".into() }, None).is_err());
    assert!(!outside.join("SKILL.md").exists());
    // 和站主自己的对话技能同名：项目里还没有的不出卡、不存；项目里已经有的（merge）照旧换那一份
    for name in ["tidy", "merge"] {
        std::fs::create_dir_all(w.data.join("skills/chat").join(name)).unwrap();
        std::fs::write(w.data.join("skills/chat").join(name).join("SKILL.md"), format!("---\nname: {name}\ndescription: 我的\n---\n我的")).unwrap();
    }
    let e = skills::propose(&root, &w.data, &json!({ "name": "tidy", "description": "整理", "body": "做法" })).unwrap_err();
    assert_eq!(e, "和你自己的技能「tidy」同名，换个名字。");
    assert!(skills::save_at(&root, &w.data, &Draft { name: "tidy".into(), description: "整理".into(), body: "做法".into() }, None).is_err());
    assert!(!root.join("skills/tidy").exists());
    let card = skills::propose(&root, &w.data, &json!({ "name": "merge", "description": "新的", "body": "新" })).unwrap().card.unwrap();
    assert_eq!(card["replaces"], true);
    assert_eq!(skills::save_at(&root, &w.data, &Draft { name: "merge".into(), description: "新的".into(), body: "新".into() }, None).unwrap(), "skills/merge/SKILL.md");
    // 两边真同名（站主手放的）：名录里只出项目那一份
    let p = store::get(&w.c, &p.uid).unwrap();
    let all = crate::chat::run::skills_for(&w.data, Some(&p));
    assert_eq!(all.iter().filter(|s| s.name == "merge").map(|s| s.origin.as_str()).collect::<Vec<_>>(), ["project"]);
}

#[test]
fn slash_skill_reads_the_skill_in_front_and_load_skill_is_listed() {
    let w = world("proj-skill-slash");
    let root = w.home.join("Documents/Studio/s");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "表", "s", Some("work")), NOW).unwrap().project;
    std::fs::create_dir_all(root.join(".claude/skills/merge")).unwrap();
    std::fs::write(root.join(".claude/skills/merge/SKILL.md"), "---\nname: merge\ndescription: 合并两张表\n---\n按学号对齐。").unwrap();
    std::fs::create_dir_all(w.data.join("skills/chat/mine")).unwrap();
    std::fs::write(w.data.join("skills/chat/mine/SKILL.md"), "---\nname: mine\ndescription: 我的写法\n---\n先结论。").unwrap();
    let conv = chat_store::create(&w.c, "合并", "pith", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    let c = chat_store::get(&w.c, &conv).unwrap();
    let you = chat_run::you_body(&w.c, &w.data, &c, "把两张表合起来", "pith", "2026-12-03", Some("/merge")).unwrap();
    let sent = you["sent"].as_str().unwrap();
    assert!(sent.contains("站主用了 /merge") && sent.contains("按学号对齐。") && sent.ends_with("把两张表合起来"), "{sent}");
    assert_eq!(you["command"], "merge");
    let you = chat_run::you_body(&w.c, &w.data, &c, "写", "pith", "2026-12-03", Some("/mine")).unwrap();
    assert!(you["sent"].as_str().unwrap().contains("站主的技能"));
    let you = chat_run::you_body(&w.c, &w.data, &c, "随便", "pith", "2026-12-03", Some("/nope")).unwrap();
    assert!(you.get("command").is_none() && !you["sent"].as_str().unwrap().contains("技能"));
    // 名录：自带的、站主的在第一块，项目的在项目层
    let all = chat_run::skills_for(&w.data, Some(&p));
    assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["project:write-skill", "research:survey", "mine", "merge", "pith"], "模板摆的 skills/pith 也算");
    let role = chat_store::role_get(&w.c, "pith").unwrap();
    let general: Vec<_> = all.iter().filter(|s| s.origin != "project").cloned().collect();
    let sys = crate::harness::prompt::system_for(&role, &crate::harness::tools::Toolbox::for_chat(true), &general, Some("项目层"));
    assert!(sys[0].text.contains("- mine：我的写法") && sys[0].text.contains("load_skill") && !sys[0].text.contains("- merge："));
    assert!(sys[0].text.contains("- 基础：calculate、ask_user、deliver、delegate、update_plan、conversation_read、ask_role、load_skill") && sys[0].text.contains("- 项目：list_directory"));
}

/// 模拟模型走一遍第 6 期的用例：「写个脚本把 data/ 里的表合并」→ 写、跑、给结果；「撤销这一回」→ 回到写之前；撤销本身也能撤销
#[test]
fn a_script_is_written_run_and_undone_through_the_loop() {
    use crate::chat::{run, store as chats};
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    if !super::undo::git_for_tests() || !cfg!(target_os = "macos") {
        return;
    }
    let w = world("proj-script");
    let root = w.home.join("Documents/Studio/d");
    let p = init::create(
        &w.c,
        &w.fence,
        &w.home,
        &Templates::builtin(),
        &req(&root, "数据", "d", Some("work")),
        NOW,
    )
    .unwrap()
    .project;
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::write(root.join("data/a.csv"), "name,n\nx,1\n").unwrap();
    std::fs::write(root.join("data/b.csv"), "name,n\ny,2\n").unwrap();
    let conv = chats::create(&w.c, "合并", "pith", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    let role = chats::role_get(&w.c, "pith").unwrap();
    let World { _dir, data, c, .. } = w;
    let env = ProjEnv::new(c, &data, &p, &conv);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    let toolbox = Toolbox::for_chat(true);
    let layer = super::context::system_block(&p, &Templates::builtin().kinds());
    let ask = |text: &str| {
        let history = {
            let c = env.c.lock().unwrap();
            let you = run::you_body(
                &c,
                &data,
                &chats::get(&c, &conv).unwrap(),
                text,
                "pith",
                "2026-12-03",
                None,
            )
            .unwrap();
            chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
            run::history(&chats::get(&c, &conv).unwrap())
        };
        let ctx = Ctx {
            model: &model,
            effort: Some("medium"),
            strong: None,
            meter: &meter,
            conversation: Some(&conv),
            env: &env,
            cancel: &cancel,
            sink: &sink,
            limits: Limits::default(),
        };
        let o = harness::run(
            &ctx,
            &prompt::system_for(&role, &toolbox, &[], Some(&layer)),
            &toolbox,
            history,
            "chat",
        );
        let mut body = run::reply_body(&o, spec.label, None, &[]);
        if let Some(r) = env.fresh_round() {
            body["undo"] = serde_json::json!(r);
        }
        chats::add_message(&env.c.lock().unwrap(), &conv, "pith", &body, NOW).unwrap();
        (o, body)
    };
    let (o, body) = ask("写个脚本把 data/ 里的表合并");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    let steps: Vec<(&str, &str)> = o
        .steps
        .iter()
        .filter(|s| ["write", "compute"].contains(&s.agent.as_str()))
        .map(|s| (s.agent.as_str(), s.text.as_str()))
        .collect();
    assert_eq!(
        steps[..2],
        [("write", "写了 merge.sh"), ("compute", "跑了 sh merge.sh")],
        "{:?}",
        o.steps
    );
    assert_eq!(
        std::fs::read_to_string(root.join("merged.csv")).unwrap(),
        "name,n\nx,1\ny,2\n"
    );
    assert!(
        o.text.contains("合并了 2 张表，3 行") && !o.text.contains("写一个合并的脚本"),
        "过程话不进回答：{}",
        o.text
    );
    let mut files: Vec<String> = body["undo"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            format!(
                "{} {}",
                f["kind"].as_str().unwrap(),
                f["path"].as_str().unwrap()
            )
        })
        .collect();
    files.sort();
    assert_eq!(files, ["create merge.sh", "create merged.csv"]);
    // 「撤销这一回」：回到写之前，data/ 不动
    let (o, body) = ask("撤销这一回");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    assert!(
        !root.join("merge.sh").exists()
            && !root.join("merged.csv").exists()
            && root.join("data/a.csv").is_file(),
        "{}",
        o.text
    );
    assert!(o.text.contains("撤销了那一回改的 2 个文件"), "{}", o.text);
    assert!(
        chats::last_round(&env.c.lock().unwrap(), &conv)
            .unwrap()
            .is_some_and(|(_, r)| r.files.iter().all(|f| f.kind == "delete")),
        "撤销本身记成这一回的改动"
    );
    // 撤销那一次撤销（界面上的「撤销」）：脚本和结果回来
    let round: super::undo::Round = serde_json::from_value(body["undo"].clone()).unwrap();
    assert_eq!(
        super::undo::undo(&data, &round, false).unwrap(),
        super::undo::Undone::Done(2)
    );
    assert!(root.join("merge.sh").is_file() && root.join("merged.csv").is_file());
    assert!(
        data.join("snapshots").join(&p.uid).is_dir()
            && !data.starts_with(&root)
            && !root.join("snapshots").exists(),
        "快照在数据目录里，不在项目文件夹里"
    );
}

/// 引擎改 Word（出新文件）：写进项目、换掉原文件，能撤销（要装好的 engine）
#[test]
fn engine_word_writes_land_in_the_project_and_can_be_undone() {
    if !super::undo::git_for_tests() {
        return;
    }
    let Some(catalog) = crate::engines::installed_for_tests(false) else {
        return;
    };
    if catalog.get("word_create").is_none() || catalog.get("word_edit").is_none() {
        return;
    }
    let dir = crate::db::tests::temp_dir("proj-word");
    let root = dir.canonicalize().unwrap();
    let data = root.join("data-dir");
    let proj = root.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let files = std::sync::Arc::new(Files::new(vec![(proj.clone(), true)]));
    let scope_files = files.clone();
    let caller = crate::engines::Caller {
        catalog: std::sync::Arc::new(catalog),
        resolve: Box::new(move |id: &str| scope_files.resolve(id)),
        mathpix: Box::new(|| None),
        meter: None,
        images: data.join("chat-images"),
        ledger: Some("off".into()),
    };
    let rec = super::undo::Recorder::new(&data, "pw", vec![proj.clone()]);
    let never = |_: &crate::harness::AskCard| false;
    let said = caller
        .call(
            "word_create",
            &serde_json::json!({ "markdown": "# 报告\n\n第一段。", "name": "报告.docx" }),
            false,
            &|| false,
            &never,
        )
        .unwrap();
    assert!(said.outputs.len() == 1 && said.source.is_none());
    let text = super::write::place(&files, &said.outputs, None, None, &|| rec.ensure()).unwrap();
    assert!(
        text.contains("报告.docx") && proj.join("报告.docx").is_file(),
        "{text}"
    );
    let first = rec.finish().unwrap();
    // 改这一份：默认换掉原文件
    let rec2 = super::undo::Recorder::new(&data, "pw", vec![proj.clone()]);
    let before = std::fs::read(proj.join("报告.docx")).unwrap();
    let said = caller.call("word_edit", &serde_json::json!({ "file": "报告.docx", "edits": [{ "para": 2, "starts_with": "第一段", "text": "改过的一段。" }] }), false, &|| false, &never).unwrap();
    assert_eq!(
        said.source.as_deref(),
        Some(proj.join("报告.docx").as_path())
    );
    let text = super::write::place(
        &files,
        &said.outputs,
        said.source.as_deref(),
        said.save_as.as_deref(),
        &|| rec2.ensure(),
    )
    .unwrap();
    assert!(text.contains("换掉了原文件"), "{text}");
    assert_ne!(std::fs::read(proj.join("报告.docx")).unwrap(), before);
    let r = rec2.finish().unwrap();
    assert_eq!(
        super::undo::undo(&data, &r, false).unwrap(),
        super::undo::Undone::Done(1)
    );
    assert_eq!(
        std::fs::read(proj.join("报告.docx")).unwrap(),
        before,
        "撤销回到改之前"
    );
    assert_eq!(
        super::undo::undo(&data, &first, false).unwrap(),
        super::undo::Undone::Done(1)
    );
    assert!(!proj.join("报告.docx").exists());
}

/// Word 正开着的那份（规则 4，2.0.5）：挂进来的文件夹里的 .docx，有锁文件就算开着；预览出的逐段对照做成改动卡，
/// 只交勾了的项再真写；写进原处、能撤销（挂进来的文件夹也拍快照）。要装好的、有 1.2.0 Word 工具的 engine（`ENGINE_BIN` 可指别处编的）
#[test]
fn a_document_open_in_word_is_shown_before_it_is_written() {
    use crate::chat::opened;
    if !super::undo::git_for_tests() {
        return;
    }
    let Some(catalog) = crate::engines::installed_for_tests(false) else {
        return;
    };
    if catalog.get("word_comment").is_none() {
        eprintln!("跳过：装着的 engine 没有 1.2.0 的 Word 工具");
        return;
    }
    let dir = crate::db::tests::temp_dir("proj-word-open");
    let root = dir.canonicalize().unwrap();
    let data = root.join("data-dir");
    let (proj, other) = (root.join("proj"), root.join("挂的"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let files = std::sync::Arc::new(Files::new(vec![(proj.clone(), true), (other.clone(), true)]));
    let scope_files = files.clone();
    let caller = crate::engines::Caller {
        catalog: std::sync::Arc::new(catalog),
        resolve: Box::new(move |id: &str| scope_files.resolve(id)),
        mathpix: Box::new(|| None),
        meter: None,
        images: data.join("chat-images"),
        ledger: Some("off".into()),
    };
    let never = |_: &crate::harness::AskCard| false;
    let doc = other.join("论文终稿.docx");
    let made = caller.call("word_create", &serde_json::json!({ "markdown": "# 题目\n\n第一段。\n\n第二段。", "name": "论文终稿.docx" }), false, &|| false, &never).unwrap();
    super::write::place(&files, &made.outputs, None, Some(&doc.to_string_lossy()), &|| {}).unwrap();
    let id = doc.to_string_lossy().into_owned();
    // 没开着：不算
    let source = (caller.resolve)(&id).unwrap();
    let target = opened::target(&files, Some(&source), None).unwrap();
    assert_eq!(target, doc);
    assert!(!opened::open_in_word(&target));
    std::fs::write(other.join("~$文终稿.docx"), b"lock").unwrap();
    assert!(opened::open_in_word(&target));
    let input = serde_json::json!({ "file": id, "edits": [{ "para": 2, "starts_with": "第一段", "text": "改过的第一段。" }, { "para": 3, "starts_with": "第二段", "text": "改过的第二段。" }] });
    let mut look = input.clone();
    look["check_only"] = serde_json::json!(true);
    let before = std::fs::read(&doc).unwrap();
    let seen = caller.call("word_edit", &look, false, &|| false, &never).unwrap();
    assert!(seen.outputs.is_empty() && std::fs::read(&doc).unwrap() == before, "只预览不出文件");
    let card = opened::card("word_edit", "论文终稿.docx", &seen.data, &seen.text);
    assert_eq!(card.title, "论文终稿.docx · 2 段", "{:?}", seen.data);
    assert_eq!(card.changes[0].before.as_deref(), Some("第一段。"));
    assert_eq!(card.changes[0].after.as_deref(), Some("改过的第一段。"));
    // 只勾第一段（逐项的卡）；对不回请求项的旧引擎整张做
    let real = opened::narrow(&card, &input, &["1".into()]).unwrap();
    let rec = super::undo::Recorder::new(&data, "pwo", vec![proj.clone(), other.clone()]);
    let said = caller.call("word_edit", &real, false, &|| false, &never).unwrap();
    let text = super::write::place(&files, &said.outputs, said.source.as_deref(), said.save_as.as_deref(), &|| rec.ensure()).unwrap();
    assert!(text.contains("换掉了原文件") && !text.contains("撤销不回来"), "{text}");
    let read = caller.call("word_read", &serde_json::json!({ "file": id }), false, &|| false, &never).unwrap().text;
    assert!(read.contains("改过的第一段"), "{read}");
    assert_eq!(read.contains("改过的第二段"), card.whole, "{read}");
    // 挂进来的文件夹里的也能撤
    let r = rec.finish().unwrap();
    assert_eq!(super::undo::undo(&data, &r, false).unwrap(), super::undo::Undone::Done(1));
    assert_eq!(std::fs::read(&doc).unwrap(), before, "撤销回到改之前");
    // 对比的两份也是文件：项目里的路径换成真路径、放行
    let cmp = caller.call("word_compare", &serde_json::json!({ "old": id, "new": id, "check_only": true }), false, &|| false, &never);
    assert!(cmp.is_ok(), "{cmp:?}");
}

/// 引擎改 Excel（agent-engine 1.1.0 的写表工具，2.0.1）：建的落在主文件夹，改一格换掉原文件，只预览的不出文件、不拍快照，
/// 撤销回到改之前（要装好的 engine）
#[test]
fn engine_excel_writes_land_in_the_project_and_can_be_undone() {
    if !super::undo::git_for_tests() {
        return;
    }
    let Some(catalog) = crate::engines::installed_for_tests(false) else {
        return;
    };
    if catalog.get("excel_create").is_none() || catalog.get("excel_edit").is_none() {
        return;
    }
    assert!(catalog.get("excel_edit").unwrap().writes && catalog.get("excel_read").is_some_and(|t| t.read_only));
    let dir = crate::db::tests::temp_dir("proj-excel");
    let root = dir.canonicalize().unwrap();
    let data = root.join("data-dir");
    let proj = root.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let files = std::sync::Arc::new(Files::new(vec![(proj.clone(), true)]));
    let scope_files = files.clone();
    let caller = crate::engines::Caller {
        catalog: std::sync::Arc::new(catalog),
        resolve: Box::new(move |id: &str| scope_files.resolve(id)),
        mathpix: Box::new(|| None),
        meter: None,
        images: data.join("chat-images"),
        ledger: Some("off".into()),
    };
    let never = |_: &crate::harness::AskCard| false;
    let call = |name: &str, input: serde_json::Value| caller.call(name, &input, false, &|| false, &never).unwrap();
    // 建：没有原文件，落在主文件夹
    let rec = super::undo::Recorder::new(&data, "px", vec![proj.clone()]);
    let said = call("excel_create", serde_json::json!({ "name": "失业率", "sheets": [{ "name": "数据", "rows": [["年份", "青年", "成人"], ["2021", "14.3", "5.1"], ["2022", "13", "4.6"]] }] }));
    assert!(said.outputs.len() == 1 && said.source.is_none());
    let text = super::write::place(&files, &said.outputs, None, None, &|| rec.ensure()).unwrap();
    assert!(text.contains("失业率.xlsx") && proj.join("失业率.xlsx").is_file(), "{text}");
    let first = rec.finish().unwrap();
    let read = call("excel_read", serde_json::json!({ "file": "失业率.xlsx" }));
    assert!(read.text.contains("14.3") && read.outputs.is_empty(), "{}", read.text);
    let before = std::fs::read(proj.join("失业率.xlsx")).unwrap();
    // 只预览：不出文件，place 什么都不写、不拍快照
    let rec2 = super::undo::Recorder::new(&data, "px", vec![proj.clone()]);
    let snapped = std::cell::Cell::new(false);
    let said = call("excel_edit", serde_json::json!({ "file": "失业率.xlsx", "changes": [{ "cell": "B3", "value": "13.5" }], "check_only": true }));
    assert!(said.outputs.is_empty());
    assert_eq!(super::write::place(&files, &said.outputs, said.source.as_deref(), None, &|| snapped.set(true)).unwrap(), "");
    assert!(!snapped.get() && std::fs::read(proj.join("失业率.xlsx")).unwrap() == before);
    // 改一格，再加一行：默认换掉原文件
    let said = call("excel_edit", serde_json::json!({ "file": "失业率.xlsx", "changes": [{ "cell": "B3", "value": "13.5" }], "add_rows": [{ "after": 3, "rows": [["2023", "12.9", "4.4"]] }] }));
    assert_eq!(said.source.as_deref(), Some(proj.join("失业率.xlsx").as_path()));
    let text = super::write::place(&files, &said.outputs, said.source.as_deref(), said.save_as.as_deref(), &|| rec2.ensure()).unwrap();
    assert!(text.contains("换掉了原文件"), "{text}");
    let read = call("excel_read", serde_json::json!({ "file": "失业率.xlsx" }));
    assert!(read.text.contains("13.5") && read.text.contains("2023"), "{}", read.text);
    let r = rec2.finish().unwrap();
    assert_eq!(super::undo::undo(&data, &r, false).unwrap(), super::undo::Undone::Done(1));
    assert_eq!(std::fs::read(proj.join("失业率.xlsx")).unwrap(), before, "撤销回到改之前");
    assert_eq!(super::undo::undo(&data, &first, false).unwrap(), super::undo::Undone::Done(1));
    assert!(!proj.join("失业率.xlsx").exists());
}

/// 一个 Code 项目（git init 了，提交用的名字写在项目里）、一段属于它的编码对话
fn code_project(w: &World, slug: &str) -> (PathBuf, store::Project, String) {
    let root = w.home.join("Documents/Studio").join(slug);
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", slug, Some("code")), NOW).unwrap().project;
    git_in(&root, &["config", "user.name", "t"]);
    git_in(&root, &["config", "user.email", "t@example.com"]);
    git_in(&root, &["config", "commit.gpgsign", "false"]);
    let conv = crate::chat::store::create(&w.c, "小工具", "coding", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    (root, p, conv)
}

/// 「工」（第 7 期）：只改得了划给它的几块（写文件、跑命令都一样），提交不了、撤销不了；这一回的改动「审」拿得到
#[test]
fn workers_only_change_their_own_areas() {
    use crate::harness::tools::Env;
    use serde_json::json;
    if !super::undo::git_for_tests() || !cfg!(target_os = "macos") {
        return;
    }
    let w = world("proj-crew-fence");
    let (root, p, conv) = code_project(&w, "fence");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("README.md"), "hi\n").unwrap();
    let World { _dir, data, c, .. } = w;
    let env = ProjEnv::new(c, &data, &p, &conv);
    let only = env.work_areas(&["src".into()]).unwrap();
    assert!(env.work_areas(&["../x".into()]).is_err() && env.work_areas(&[".git/config".into()]).is_err());
    env.project_scoped("write_file", &json!({ "path": "src/b.rs", "content": "fn b() {}\n" }), false, &only).unwrap();
    let e = env.project_scoped("write_file", &json!({ "path": "README.md", "content": "改了\n" }), false, &only).unwrap_err();
    assert!(e.contains("不在划给你的范围里"), "{e}");
    let e = env.project_scoped("write_patch", &json!({ "edits": [{ "path": "README.md", "old_text": "hi", "new_text": "改了" }] }), false, &only).unwrap_err();
    assert!(e.contains("不在划给你的范围里"), "{e}");
    let out = env.project_scoped("bash_run", &json!({ "command": "echo z > src/c.rs; echo y > README.md" }), false, &only).unwrap().text;
    assert!(root.join("src/c.rs").is_file(), "{out}");
    assert_eq!(std::fs::read_to_string(root.join("README.md")).unwrap(), "hi\n", "{out}");
    assert!(out.contains("「工」的命令只能写划给你的几块"), "{out}");
    // 提交、撤销不归「工」
    let out = env.project_scoped("bash_run", &json!({ "command": "git add -A && git commit -q -m x" }), false, &only).unwrap().text;
    let head = std::process::Command::new("git").args(["rev-parse", "--verify", "HEAD"]).current_dir(&root).output().unwrap();
    assert!(!head.status.success(), "「工」提交不了：{out}");
    assert!(env.project_scoped("undo_round", &json!({}), false, &only).is_err());
    // 「审」拿到的：这一回改的，没改的不在里面
    let diff = env.round_diff().unwrap();
    assert!(diff.contains("src/b.rs") && diff.contains("src/c.rs") && !diff.contains("README.md"), "{diff}");
}

/// 一批里两个「工」划的重叠：后一个被拒，前一个照做
#[test]
fn overlapping_workers_in_one_batch_are_rejected() {
    use crate::gateway::mock::{Brain, MockModel, Turn};
    use crate::gateway::{Part, Request, catalog, meter::Meter};
    use crate::harness::{self, Ctx, Limits, prompt, tools::Toolbox};
    if !super::undo::git_for_tests() || !cfg!(target_os = "macos") {
        return;
    }
    fn brain() -> Brain {
        Box::new(|req: &Request| {
            if !req.tools.iter().any(|t| t.name == "delegate") {
                return Turn::text("（模拟）做完了。");
            }
            let results: Vec<String> = req.messages.iter().flat_map(|m| m.parts.iter()).filter_map(|p| match p {
                Part::ToolResult { output, .. } => Some(output.clone()),
                _ => None,
            }).collect();
            if !results.is_empty() {
                return Turn::text(results.join("\n---\n"));
            }
            Turn {
                calls: vec![
                    ("delegate".into(), serde_json::json!({ "kind": "work", "title": "整个 src", "task": "改 src", "paths": ["src"] })),
                    ("delegate".into(), serde_json::json!({ "kind": "work", "title": "a.rs", "task": "改 a.rs", "paths": ["src/a.rs"] })),
                ],
                ..Default::default()
            }
        })
    }
    let w = world("proj-crew-overlap");
    let (_root, p, conv) = code_project(&w, "overlap");
    let role = crate::chat::store::role_get(&w.c, "coding").unwrap();
    let World { _dir, data, c, .. } = w;
    let mut env = ProjEnv::new(c, &data, &p, &conv);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    env.crew = Some((Box::new(MockModel::with_brain(spec, brain())), Box::new(MockModel::with_brain(spec, brain()))));
    let model = MockModel::with_brain(spec, brain());
    let meter = Meter::new(&_dir.join("meter"), 30.0, Default::default());
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let toolbox = Toolbox::for_chat(true);
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &|_| {}, limits: Limits::default() };
    let o = harness::run(&ctx, &prompt::system_for(&role, &toolbox, &[], None), &toolbox, vec![crate::gateway::Message::user("分头改")], "chat");
    assert!(o.text.contains("「工」「整个 src」交回的报告"), "{}", o.text);
    assert!(o.text.contains("和同一批的「整个 src」划的文件重叠了"), "{}", o.text);
    assert_eq!(o.board.iter().filter(|b| b.status == "done").count(), 1, "{:?}", o.board);
}

/// 编码角色走一遍（第 7 期，模拟模型）：两个「工」各写一个文件 → 跑测试 → 「审」看这一回的改动 → 模型自己提交；
/// 任务板记着三格；项目不再记预设
#[test]
fn a_coding_round_splits_reviews_and_commits_through_the_loop() {
    use crate::chat::{run, store as chats};
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    if !super::undo::git_for_tests() || !cfg!(target_os = "macos") {
        return;
    }
    let w = world("proj-crew");
    let (root, p, conv) = code_project(&w, "crew");
    let role = chats::role_get(&w.c, "coding").unwrap();
    let World { _dir, data, c, .. } = w;
    let mut env = ProjEnv::new(c, &data, &p, &conv);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    env.crew = Some((Box::new(MockModel::with_brain(spec, harness::brain::brain())), Box::new(MockModel::with_brain(spec, harness::brain::brain()))));
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let toolbox = Toolbox::for_chat(true);
    let layer = super::context::system_block(&p, &Templates::builtin().kinds());
    let history = {
        let c = env.c.lock().unwrap();
        let you = run::you_body(&c, &data, &chats::get(&c, &conv).unwrap(), "做个数词的小工具，分头写", "coding", "2026-12-03", None).unwrap();
        chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
        run::history(&chats::get(&c, &conv).unwrap())
    };
    let ctx = Ctx { model: &model, effort: Some("medium"), strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &|_| {}, limits: Limits::default() };
    let o = harness::run(&ctx, &prompt::system_for(&role, &toolbox, &[], Some(&layer)), &toolbox, history, "chat");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    assert_eq!(std::fs::read_to_string(root.join("tools/count.py")).unwrap(), harness::brain::COUNT_PY);
    assert_eq!(std::fs::read_to_string(root.join("tests/test_count.py")).unwrap(), harness::brain::TEST_PY);
    assert!(o.text.contains("改的 2 个文件") && o.text.contains("结论：通过"), "「审」拿到这一回两个「工」的改动：{}", o.text);
    let board: Vec<(&str, &str)> = o.board.iter().map(|b| (b.kind.as_str(), b.status.as_str())).collect();
    assert_eq!(board, [("work", "done"), ("work", "done"), ("review", "done")]);
    // 「工」「审」的步骤挂在各自那一格下面
    let subs: std::collections::BTreeSet<&str> = o.steps.iter().filter_map(|s| s.sub.as_deref()).collect();
    assert_eq!(subs.len(), 3, "{:?}", o.steps);
    // 模型自己提交的
    let log = std::process::Command::new("git").args(["log", "--format=%s"]).current_dir(&root).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "加一个数词的小工具");
    let body = run::reply_body(&o, spec.label, None, &[]);
    assert_eq!(body["board"].as_array().map(Vec::len), Some(3));
    // 这一回改的：两个「工」写的算在里面
    let r = env.fresh_round().unwrap();
    let mut files: Vec<String> = r.files.iter().map(|f| f.path.clone()).collect();
    files.sort();
    assert!(files.contains(&"tests/test_count.py".to_string()) && files.contains(&"tools/count.py".to_string()), "{files:?}");
}

/// 第 8 期：做个网页（模拟的脑子）：写页面、留着起 dev server、截一张、预览的交付卡；模型起的后台命令这一回结束就停，
/// 留着的跨回合还在、退出 Pith 时停；一个项目最多留 4 个。后台命令的表是进程里一张，停全部的都在这一个测试里做
#[test]
fn background_commands_stop_with_the_round_and_kept_servers_with_pith() {
    use super::background as bg;
    use crate::chat::{run, store as chats};
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    if !cfg!(target_os = "macos") || !super::undo::git_for_tests() {
        return;
    }
    let w = world("proj-page");
    let root = w.home.join("Documents/Studio/web");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "网页", "web", Some("code")), NOW).unwrap().project;
    let conv = chats::create(&w.c, "网页", "pith", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    let role = chats::role_get(&w.c, "pith").unwrap();
    let World { _dir, data, c, .. } = w;
    let env = ProjEnv::new(c, &data, &p, &conv);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    let toolbox = Toolbox::for_chat(true);
    assert!(toolbox.has("bash_background") && toolbox.has("page_screenshot") && toolbox.gathers("bash_background"));
    assert!(!Toolbox::worker(false).has("bash_background") && !Toolbox::subagent().has("page_screenshot"), "「工」、子代理没有");
    let layer = super::context::system_block(&p, &Templates::builtin().kinds());
    let ask = |text: &str| {
        let history = {
            let c = env.c.lock().unwrap();
            let you = run::you_body(&c, &data, &chats::get(&c, &conv).unwrap(), text, "pith", "2026-12-03", None).unwrap();
            chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
            run::history(&chats::get(&c, &conv).unwrap())
        };
        let ctx = Ctx { model: &model, effort: Some("medium"), strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let o = harness::run(&ctx, &prompt::system_for(&role, &toolbox, &[], Some(&layer)), &toolbox, history, "chat");
        // 这一回结束（`chat::run::answer` 里同一句）
        bg::stop_owned(&conv);
        let body = run::reply_body(&o, spec.label, None, &[]);
        chats::add_message(&env.c.lock().unwrap(), &conv, "pith", &body, NOW).unwrap();
        (o, body)
    };
    let wait_until = |what: &dyn Fn() -> bool| {
        let start = std::time::Instant::now();
        while !what() && start.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        what()
    };
    let get = |url: &str| -> Option<String> {
        use std::io::{Read, Write};
        let port = bg::port_of(url)?;
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
        write!(s, "GET / HTTP/1.0\r\nHost: localhost\r\n\r\n").ok()?;
        let mut out = String::new();
        s.read_to_string(&mut out).ok()?;
        Some(out)
    };

    let (o, body) = ask("做个网页");
    assert_eq!(o.ending, Ending::Done, "{:?} {:?}", o.note, o.steps);
    let steps: Vec<&str> = o.steps.iter().map(|s| s.text.as_str()).collect();
    assert!(steps.iter().any(|s| s.starts_with("写了 index.html")) && steps.iter().any(|s| s.starts_with("在后台起了 python3")), "{steps:?}");
    assert!(steps.iter().any(|s| s.starts_with("截了 http://127.0.0.1:")), "能看图的模型截了一张：{steps:?}");
    assert_eq!(body["delivery"]["kind"], "page");
    let url = body["delivery"]["url"].as_str().unwrap().to_string();
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    // 留着的跨回合还在
    let kept: Vec<bg::Info> = bg::list(&p.uid).iter().map(|b| b.info()).collect();
    assert!(kept.len() == 1 && kept[0].keep && kept[0].status == bg::Status::Running && kept[0].port == bg::port_of(&url), "{kept:?}");
    assert!(get(&url).is_some_and(|r| r.contains("index.html") || r.contains("小网页")), "dev server 在");

    // 模型起的：这一回结束一起停
    let started = env.act("bash_background", &serde_json::json!({ "action": "start", "command": "sleep 600", "name": "slow" }), false, &env.files).unwrap().text;
    assert!(started.contains("这一回结束时一起停"), "{started}");
    let read = env.act("bash_background", &serde_json::json!({ "action": "list" }), false, &env.files).unwrap().text;
    assert!(read.contains("「slow」在跑") && read.contains("留着的 dev server 「dev」在跑"), "{read}");
    let slow = bg::list(&p.uid).into_iter().find(|b| b.name == "slow").unwrap();
    bg::stop_owned(&conv);
    assert!(wait_until(&|| !slow.running()), "这一回起的停了");
    assert!(bg::list(&p.uid).iter().any(|b| b.name == "dev" && b.running()), "留着的不停");
    // 推送、改历史的不让放后台
    assert!(env.act("bash_background", &serde_json::json!({ "action": "start", "command": "git push" }), false, &env.files).is_err());
    // 一个项目最多留 4 个
    for i in 0..3 {
        env.act("bash_background", &serde_json::json!({ "action": "start", "command": "sleep 600", "name": format!("k{i}"), "keep": true }), false, &env.files).unwrap();
    }
    let fifth = env.act("bash_background", &serde_json::json!({ "action": "start", "command": "sleep 600", "keep": true }), false, &env.files);
    assert!(fifth.is_err_and(|e| e.contains("4 个")));
    // 说「停掉」：模拟的脑子 list 再一个个 stop
    let (o, _) = ask("把后台的都停掉");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    assert!(wait_until(&|| bg::list(&p.uid).iter().all(|b| !b.running())), "都停了");
    assert!(get(&url).is_none(), "dev server 没了");
    // 退出 Pith：留着的全停
    env.act("bash_background", &serde_json::json!({ "action": "start", "command": "sleep 600", "name": "late", "keep": true }), false, &env.files).unwrap();
    bg::stop_all();
    assert!(bg::list(&p.uid).iter().all(|b| !b.running()), "退出时一个不留");
}
