//! 项目（fresh）：两种类型的骨架、有东西的只挂上、`.pith` 认回来、加一种类型只加文件夹、删项目对话还在；
//! 项目里的只读工具、技能、引擎改文件写进项目和撤销，模拟模型走一遍。
//! 升级、导出恢复带上项目的表：`transfer/tests.rs` 的 rich_library 调 `sample`。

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
    World { fence: Fence::new(&home, &data, &data.join("Studio")), home, data, c: memory_db(), _dir: dir }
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
fn templates_have_two_kinds_with_their_files() {
    let t = Templates::builtin();
    let kinds = t.kinds();
    assert_eq!(kinds.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["work", "research"]);
    for k in &kinds {
        assert_eq!(k.questions.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), ["stack", "check", "boundaries"], "{} 的问答", k.id);
        for q in &k.questions {
            assert!(!q.default.is_empty(), "{}.{} 有默认回答", k.id, q.key);
        }
    }
}

#[test]
fn empty_folders_get_the_whole_skeleton_per_kind() {
    let w = world("proj-skeleton");
    let base = w.home.join("Documents/Studio");
    for kind in ["work", "research"] {
        let root = base.join(format!("demo-{kind}"));
        let mut r = req(&root, &format!("演示 {kind}"), &format!("demo-{kind}"), Some(kind));
        r.answers.insert("stack".into(), "Rust 和 TypeScript".into());
        let made = init::create(&w.c, &w.fence, &base, &Templates::builtin(), &r, NOW).unwrap();
        assert_eq!(made.how, How::Initialized);
        assert!(made.project.initialized && made.project.kind.as_deref() == Some(kind));
        let mut want = vec![
            ".agents/", ".agents/skills → ../skills", ".claude/", ".claude/skills → ../skills", ".pith/", ".pith/project.json", "AGENTS.md → CLAUDE.md", "CLAUDE.md", "docs/", "docs/decisions/", "skills/",
        ];
        want.sort();
        assert_eq!(tree(&root), want, "{kind} 的骨架");
        assert!(!root.join("README.md").exists(), "不带 README.md");
        let claude = std::fs::read_to_string(root.join("CLAUDE.md")).unwrap();
        assert!(claude.contains(&format!("演示 {kind}")) && claude.contains(&format!("demo-{kind}")) && claude.contains("2026-12-03"), "占位符换好了");
        assert!(!claude.contains("{{"), "没有剩下的占位符");
        assert!(claude.contains("Rust 和 TypeScript"), "站主的回答写进去了");
        assert_eq!(std::fs::read_to_string(root.join("AGENTS.md")).unwrap(), claude, "AGENTS.md 指向 CLAUDE.md");
        assert_eq!(init::read_marker(&root).as_deref(), Some(made.project.uid.as_str()), ".pith 记着 uid");
        assert!(claude.contains("不用 Git") && claude.contains("## 规矩"));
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
    let made = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "Pith", "pith", Some("work")), NOW).unwrap();
    assert_eq!(made.how, How::Attached);
    assert!(!made.project.initialized && made.wrote.is_empty());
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
    // 开发版的默认位置：数据目录下的 Studio/Projects
    let home_default = crate::project::default_home(&w.c, &w.data);
    assert_eq!(home_default, w.data.join("Studio/Projects"));
    let r = Request { path: None, name: "默认位置".into(), slug: "here".into(), kind: Some("work".into()), answers: Default::default() };
    let made = init::create(&w.c, &w.fence, &home_default, &t, &r, NOW).unwrap();
    assert_eq!(Path::new(&made.project.root), w.data.join("Studio/Projects/here"));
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

/// 清空库以后第一次启动：Studio 里两层（`Studio/*/`、`Studio/Projects/*/`）带 `.pith` 的项目认回来，名字用文件夹名；
/// 放原件的 `Library/` 里的、更深的不认；已经在库里的不重复
#[test]
fn projects_in_studio_come_back_after_the_library_is_cleared() {
    let w = world("proj-adopt");
    let t = Templates::builtin();
    let studio = w.data.join("Studio");
    let a = init::create(&w.c, &w.fence, &w.home, &t, &req(&studio.join("读书会"), "国富论读书会", "wn", Some("research")), NOW).unwrap();
    let b = init::create(&w.c, &w.fence, &w.home, &t, &req(&studio.join("Projects/thesis"), "毕业论文", "thesis", Some("research")), NOW).unwrap();
    // 不该认的：Library 里、往深一层的（复制一份 .pith 进去）
    for odd in ["Library/9/假的", "读书会/子文件夹/再深"] {
        std::fs::create_dir_all(studio.join(odd)).unwrap();
        std::fs::create_dir_all(studio.join(odd).join(".pith")).unwrap();
        std::fs::write(studio.join(odd).join(".pith/project.json"), serde_json::json!({ "uid": crate::common::new_uid().unwrap() }).to_string()).unwrap();
    }
    // 清空的库（3.0.0 升级、换了库）：第一次启动
    let fresh = memory_db();
    crate::studio::on_startup(&fresh, &w.data);
    let mut got: Vec<(String, String, String)> = store::list(&fresh).unwrap().into_iter().map(|p| (p.uid, p.name, p.root)).collect();
    got.sort_by(|x, y| x.2.cmp(&y.2));
    let real = |p: PathBuf| p.canonicalize().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        got,
        [(b.project.uid.clone(), "thesis".to_string(), real(studio.join("Projects/thesis"))), (a.project.uid.clone(), "读书会".to_string(), real(studio.join("读书会")))]
    );
    assert!(store::list(&fresh).unwrap().iter().all(|p| p.initialized && !p.missing));
    // 再启动一次：不重复
    crate::studio::on_startup(&fresh, &w.data);
    assert_eq!(store::list(&fresh).unwrap().len(), 2);
}

#[test]
fn another_kind_is_just_a_folder() {
    let w = world("proj-fourth");
    let src = w.home.join("templates");
    // 照编进来的两种复制一份，再加一种「design」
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
    std::fs::write(design.join("CLAUDE.md"), "# CLAUDE.md — {{name}}\n\n{{stack}}\n").unwrap();
    std::fs::write(design.join("docs/brief.md"), "# 简报 {{slug}}\n").unwrap();
    // 缺 CLAUDE.md 的不算一种
    std::fs::create_dir_all(src.join("broken")).unwrap();
    std::fs::write(src.join("broken/kind.json"), r#"{ "name": "Broken" }"#).unwrap();
    let t = Templates::from_dir(&src);
    assert_eq!(t.kinds().iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["work", "research", "design"]);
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
    let conv = crate::chat::store::create(&w.c, "在项目里问一句", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&made.project.uid)).unwrap();
    assert_eq!(crate::chat::store::get(&w.c, &conv).unwrap().project.as_deref(), Some(made.project.uid.as_str()));
    assert_eq!(store::of_conversation(&w.c, &conv).unwrap().unwrap().uid, made.project.uid);
    let listed = crate::chat::store::list(&w.c).unwrap();
    assert_eq!(listed.iter().find(|s| s.uid == conv).unwrap().project.as_deref(), Some(made.project.uid.as_str()));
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
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "y", "y", Some("work")), NOW).unwrap().project;
    let patch = store::Patch { name: Some("  新名字 ".into()), kbs: Some(vec!["kb1".into()]), kind: Some(String::new()), ..Default::default() };
    let p2 = store::update(&w.c, &p.uid, &patch, NOW).unwrap();
    assert_eq!((p2.name.as_str(), p2.kbs.clone(), p2.kind.clone()), ("新名字", vec!["kb1".to_string()], None));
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
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("work")), NOW).unwrap().project;
    let block = super::context::system_block(&p, &Templates::builtin().kinds());
    assert!(block.starts_with("这段对话属于项目「小工具」（Work，出文档和表格；英文短名 z）。"), "{block}");
    assert!(block.contains("主文件夹里的 CLAUDE.md") && block.contains("# CLAUDE.md — 小工具"));
    assert!(block.contains("规矩在 CLAUDE.md，取舍在 docs/decisions/，做法在 skills/"));
    assert!(!super::context::env_note(&p).contains("git"), "没有 .git 不提 git");
    git_in(&root, &["init", "-q", "-b", "main"]);
    let env = super::context::env_note(&p);
    assert!(env.contains("主文件夹") && env.contains("git 在 main"), "{env}");
    // /init 的指示：列出两种类型和要问的；在项目里说不用再起
    let t = Templates::builtin();
    let note = super::context::command_note("init", None, &t, &w.data.join("Studio")).unwrap();
    assert!(note.contains("ask_user") && note.contains("project_init") && note.contains("work（Work，出文档和表格）") && note.contains("research"));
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
    /// ASK 卡：答之前什么都没建；挑第一项（Work，推荐的）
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
    let conv = chats::create(&w.c, "/init", &[], None, None, NOW).unwrap();
    let instructions = chats::chat_prompt(&w.c).unwrap();
    let home_default = crate::project::default_home(&w.c, &w.data);
    assert_eq!(home_default, w.data.join("Studio/Projects"), "测试的默认位置在数据目录下，不碰 ~/Documents/Studio");
    let World { _dir, home, data, fence, c } = w;
    let env = InitEnv { c: std::sync::Mutex::new(c), fence, home_default: home_default.clone(), conv: conv.clone() };
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0);
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    assert!(Toolbox::for_chat(false).has("project_init") && !Toolbox::for_chat(true).has("project_init"), "只在还没有项目的对话里给");
    let ask = |text: &str, command: Option<&str>| {
        let (toolbox, history) = {
            let c = env.c.lock().unwrap();
            let you = run::you_body(&c, &data, &chats::get(&c, &conv).unwrap(), text, "2026-12-03", command).unwrap();
            chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
            let conv = chats::get(&c, &conv).unwrap();
            (Toolbox::for_chat(conv.project.is_some()), run::history(&conv))
        };
        let ctx = Ctx { model: &model, effort: Some("medium"), meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let o = harness::run(&ctx, &prompt::system_for(&instructions, &toolbox, &[], None), &toolbox, history, "chat");
        let body = run::reply_body(&o, spec.label, None, &[]);
        chats::add_message(&env.c.lock().unwrap(), &conv, "pith", &body, NOW).unwrap();
        o
    };
    // 一张 ASK 卡，答了同一回接着调 project_init
    let second = ask("起一个项目", Some("init"));
    assert_eq!(second.ending, Ending::Done);
    assert_eq!(second.asks.len(), 1);
    let questions = &second.asks[0].card.questions;
    assert_eq!(questions.len(), 1);
    assert!(questions[0].options.iter().all(|o| o.preview.as_deref().is_some_and(|p| p.starts_with("# CLAUDE.md"))));
    assert!(second.steps.iter().any(|s| s.agent == "save" && s.text.starts_with("起了项目「演示」")), "{:?}", second.steps);
    assert!(second.text.contains("起好了"), "{}", second.text);
    let c = env.c.lock().unwrap();
    let p = store::of_conversation(&c, &conv).unwrap().expect("这段对话属于新项目");
    assert_eq!((p.name.as_str(), p.kind.as_deref(), p.initialized), ("演示", Some("work"), true));
    let root = Path::new(&p.root);
    assert!(root.starts_with(&home_default) && root.join("CLAUDE.md").is_file());
    assert!(!home.join("Documents/Studio").exists(), "没有在 ~/Documents/Studio 里写东西");
    // 项目里再用 /init：指示说已经属于项目
    let conv_now = chats::get(&c, &conv).unwrap();
    let you = run::you_body(&c, &data, &conv_now, "再起一个", "2026-12-03", Some("/init")).unwrap();
    assert!(you["sent"].as_str().unwrap().contains("已经属于项目「演示」") && you["command"] == "init");
}

// ---------- 项目里的工具 ----------

use super::read::Files;
use serde_json::json;

/// 只在测试里跑的 git（身份用 -c 传，不改任何 git 配置）
fn git_in(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(args).current_dir(root).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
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
    assert_eq!(project, ["list_directory", "read_file", "find_files", "search_text", "propose_skill", "read_notebook", "undo_round"]);
    // 撤销跟着写的文字是过程话
    assert!(Toolbox::for_chat(true).gathers("undo_round") && !Toolbox::for_chat(true).gathers("ask_user"));
    assert!(!outside.iter().any(|(p, _)| p == "project"));
    // 顺序：固定工具 → 项目 → 引擎
    let last_fixed = inside.iter().rposition(|(p, _)| ["basic", "kb", "library", "web"].contains(&p.as_str())).unwrap();
    let first_project = inside.iter().position(|(p, _)| p == "project").unwrap();
    let last_project = inside.iter().rposition(|(p, _)| p == "project").unwrap();
    assert!(last_fixed < first_project && inside[last_project + 1..].iter().all(|(p, _)| p != "project" && !["basic", "kb", "library", "web"].contains(&p.as_str())));
    // 系统提示的项目层：只读的工具、引擎改文件、撤销；不提写文件、跑命令
    let w = world("proj-layer");
    let root = w.home.join("Documents/Studio/z");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("work")), NOW).unwrap().project;
    let block = super::context::system_block(&p, &Templates::builtin().kinds());
    assert!(block.contains("read_file") && block.contains("undo_round") && block.contains("引擎工具"), "{block}");
    for gone in ["write_file", "bash_run", "handoff_write", "inbox_"] {
        assert!(!block.contains(gone), "{gone}");
    }
    // 斜杠命令只剩 /init
    let t = Templates::builtin();
    assert_eq!(super::context::COMMANDS, ["init"]);
    for cmd in ["handoff", "takeover", "organize"] {
        assert!(super::context::command_note(cmd, Some(&p), &t, &w.data).is_none(), "{cmd}");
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
        }
    }

    /// `read_notebook`、撤销（`ChatEnv::act` 的做法，不弹卡）
    fn act(&self, name: &str, input: &serde_json::Value, vision: bool, files: &Files) -> Result<super::act::Said, String> {
        let rec = self.undo.lock().unwrap().clone();
        let choose = |_: &crate::harness::AskCard| None;
        let last = || crate::chat::store::last_round(&self.c.lock().unwrap(), &self.conv);
        let mark = |id: i64| crate::chat::store::mark_undone(&self.c.lock().unwrap(), id, NOW);
        let images = self.data.join("chat-images");
        let act = super::act::Act {
            files,
            data: &self.data,
            recorder: &rec,
            choose: &choose,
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
    ) -> Result<super::act::Said, String> {
        if super::act::NAMES.contains(&name) {
            return self.act(name, input, vision, &self.files);
        }
        match name {
            "propose_skill" => super::skills::propose(&self.files.root, &self.data, input),
            _ => super::read::call(&self.files, name, input).map(|text| super::act::Said {
                text,
                card: None,
                ..Default::default()
            }),
        }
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
    fn web_fetch(&self, _ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("没有".into())
    }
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
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "小工具", "z", Some("work")), NOW).unwrap().project;
    std::fs::create_dir_all(root.join("skills/merge")).unwrap();
    std::fs::write(root.join("skills/merge/SKILL.md"), "---\nname: merge\ndescription: 旧的\n---\n旧").unwrap();
    // 提议：一张卡，没点「存」不落盘
    let said = skills::propose(&root, &w.data.join("Studio/Skills"), &json!({ "name": "Merge Tables", "description": "合并两张表，\n按学号对齐", "body": "---\nname: x\n---\n# 做法\n\n1. 读表头" })).unwrap();
    let card = said.card.unwrap();
    assert_eq!((card["name"].as_str(), card["path"].as_str(), card["replaces"].as_bool()), (Some("merge-tables"), Some("skills/merge-tables/SKILL.md"), Some(false)));
    assert_eq!(card["description"], "合并两张表， 按学号对齐");
    assert_eq!(card["body"], "# 做法\n\n1. 读表头", "模型多写的 --- 头去掉");
    assert!(!root.join("skills/merge-tables").exists());
    // 同名的是换掉
    let again = skills::propose(&root, &w.data.join("Studio/Skills"), &json!({ "name": "merge", "description": "新的", "body": "新" })).unwrap().card.unwrap();
    assert_eq!((again["path"].as_str(), again["replaces"].as_bool()), (Some("skills/merge/SKILL.md"), Some(true)));
    // 像密钥的存不进去（提的时候、存的时候都查）
    let e = skills::propose(&root, &w.data.join("Studio/Skills"), &json!({ "name": "deploy", "description": "发布", "body": "api_key = sk-abcdef1234567890abcdef12" })).unwrap_err();
    assert!(e.contains("像密钥"), "{e}");
    assert!(skills::save_at(&root, &w.data.join("Studio/Skills"), &Draft { name: "deploy".into(), description: "发布".into(), body: "token: ghp_ABCdef123456789012345678".into() }, None).is_err());
    assert!(skills::propose(&root, &w.data.join("Studio/Skills"), &json!({ "name": "坏名字", "description": "x", "body": "y" })).is_err());
    // 对话里那张卡上点「存」：写进项目、卡上记下存在哪
    let conv = chat_store::create(&w.c, "合并", &[], None, None, NOW).unwrap();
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
    assert!(skills::save_at(&root, &w.data.join("Studio/Skills"), &Draft { name: "out".into(), description: "x".into(), body: "y".into() }, None).is_err());
    assert!(!outside.join("SKILL.md").exists());
    // 和站主自己的对话技能同名：项目里还没有的不出卡、不存；项目里已经有的（merge）照旧换那一份
    for name in ["tidy", "merge"] {
        std::fs::create_dir_all(w.data.join("Studio/Skills").join(name)).unwrap();
        std::fs::write(w.data.join("Studio/Skills").join(name).join("SKILL.md"), format!("---\nname: {name}\ndescription: 我的\n---\n我的")).unwrap();
    }
    let e = skills::propose(&root, &w.data.join("Studio/Skills"), &json!({ "name": "tidy", "description": "整理", "body": "做法" })).unwrap_err();
    assert_eq!(e, "和你自己的技能「tidy」同名，换个名字。");
    assert!(skills::save_at(&root, &w.data.join("Studio/Skills"), &Draft { name: "tidy".into(), description: "整理".into(), body: "做法".into() }, None).is_err());
    assert!(!root.join("skills/tidy").exists());
    let card = skills::propose(&root, &w.data.join("Studio/Skills"), &json!({ "name": "merge", "description": "新的", "body": "新" })).unwrap().card.unwrap();
    assert_eq!(card["replaces"], true);
    assert_eq!(skills::save_at(&root, &w.data.join("Studio/Skills"), &Draft { name: "merge".into(), description: "新的".into(), body: "新".into() }, None).unwrap(), "skills/merge/SKILL.md");
    // 两边真同名（站主手放的）：名录里只出项目那一份
    let p = store::get(&w.c, &p.uid).unwrap();
    let all = crate::chat::run::skills_for(&w.data.join("Studio/Skills"), Some(&p));
    assert_eq!(all.iter().filter(|s| s.name == "merge").map(|s| s.origin.as_str()).collect::<Vec<_>>(), ["project"]);
}

#[test]
fn slash_skill_reads_the_skill_in_front_and_load_skill_is_listed() {
    let w = world("proj-skill-slash");
    let root = w.home.join("Documents/Studio/s");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "表", "s", Some("work")), NOW).unwrap().project;
    std::fs::create_dir_all(root.join(".claude/skills/merge")).unwrap();
    std::fs::write(root.join(".claude/skills/merge/SKILL.md"), "---\nname: merge\ndescription: 合并两张表\n---\n按学号对齐。").unwrap();
    std::fs::create_dir_all(w.data.join("Studio/Skills/mine")).unwrap();
    std::fs::write(w.data.join("Studio/Skills/mine/SKILL.md"), "---\nname: mine\ndescription: 我的写法\n---\n先结论。").unwrap();
    let conv = chat_store::create(&w.c, "合并", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    let c = chat_store::get(&w.c, &conv).unwrap();
    let you = chat_run::you_body(&w.c, &w.data, &c, "把两张表合起来", "2026-12-03", Some("/merge")).unwrap();
    let sent = you["sent"].as_str().unwrap();
    assert!(sent.contains("站主用了 /merge") && sent.contains("按学号对齐。") && sent.ends_with("把两张表合起来"), "{sent}");
    assert_eq!(you["command"], "merge");
    let you = chat_run::you_body(&w.c, &w.data, &c, "写", "2026-12-03", Some("/mine")).unwrap();
    assert!(you["sent"].as_str().unwrap().contains("站主的技能"));
    let you = chat_run::you_body(&w.c, &w.data, &c, "随便", "2026-12-03", Some("/nope")).unwrap();
    assert!(you.get("command").is_none() && !you["sent"].as_str().unwrap().contains("技能"));
    // 名录：自带的、站主的在第一块，项目的在项目层
    let all = chat_run::skills_for(&w.data.join("Studio/Skills"), Some(&p));
    assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["project:write-skill", "mine", "merge"]);
    let instructions = chat_store::chat_prompt(&w.c).unwrap();
    let general: Vec<_> = all.iter().filter(|s| s.origin != "project").cloned().collect();
    let sys = crate::harness::prompt::system_for(&instructions, &crate::harness::tools::Toolbox::for_chat(true), &general, Some("项目层"));
    assert!(sys[0].text.contains("- mine：我的写法") && sys[0].text.contains("load_skill") && !sys[0].text.contains("- merge："));
    assert!(sys[0].text.contains("- 基础：calculate、ask_user、deliver、update_plan、conversation_read、load_skill") && sys[0].text.contains("- 项目：list_directory"));
}

/// 引擎交回的文件写进项目（`write::place`，像 `word_*` 那样）记成这一回的改动；模拟模型走「撤销这一回」→ 回到写之前；撤销本身也能撤销
#[test]
fn an_engine_write_is_undone_through_the_loop() {
    use crate::chat::{run, store as chats};
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    if !super::undo::git_for_tests() {
        return;
    }
    let w = world("proj-undo-loop");
    let root = w.home.join("Documents/Studio/d");
    let p = init::create(&w.c, &w.fence, &w.home, &Templates::builtin(), &req(&root, "数据", "d", Some("work")), NOW).unwrap().project;
    std::fs::write(root.join("报告.docx"), "old").unwrap();
    let conv = chats::create(&w.c, "改报告", &[], None, None, NOW).unwrap();
    store::set_conversation(&w.c, &conv, Some(&p.uid)).unwrap();
    let instructions = chats::chat_prompt(&w.c).unwrap();
    let World { _dir, data, c, .. } = w;
    let env = ProjEnv::new(c, &data, &p, &conv);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&_dir.join("meter"), 30.0);
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    let toolbox = Toolbox::for_chat(true);
    let layer = super::context::system_block(&p, &Templates::builtin().kinds());
    // 一回：引擎交回改好的 报告.docx 和一份新的 附录.pdf
    {
        let c = env.c.lock().unwrap();
        let you = run::you_body(&c, &data, &chats::get(&c, &conv).unwrap(), "把报告改一下", "2026-12-03", None).unwrap();
        chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
    }
    let out = |name: &str, bytes: &[u8]| crate::engines::Output { filename: name.into(), mime_type: "application/octet-stream".into(), bytes: bytes.to_vec() };
    let rec = env.undo.lock().unwrap().clone();
    let said = super::write::place(&env.files, &[out("报告.docx", b"new")], Some(&env.files.root.join("报告.docx")), None, &|| rec.ensure()).unwrap();
    assert!(said.contains("换掉了原文件"), "{said}");
    super::write::place(&env.files, &[out("附录.pdf", b"pdf")], None, None, &|| rec.ensure()).unwrap();
    let round = env.fresh_round().expect("改了文件");
    let mut files: Vec<String> = round.files.iter().map(|f| format!("{} {}", f.kind, f.path)).collect();
    files.sort();
    assert_eq!(files, ["create 附录.pdf", "modify 报告.docx"]);
    chats::add_message(&env.c.lock().unwrap(), &conv, "pith", &serde_json::json!({ "paragraphs": ["改好了。"], "undo": round }), NOW).unwrap();
    // 「撤销这一回」：回到写之前
    let history = {
        let c = env.c.lock().unwrap();
        let you = run::you_body(&c, &data, &chats::get(&c, &conv).unwrap(), "撤销这一回", "2026-12-03", None).unwrap();
        chats::add_message(&c, &conv, "you", &you, NOW).unwrap();
        run::history(&chats::get(&c, &conv).unwrap())
    };
    let ctx = Ctx { model: &model, effort: Some("medium"), meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = harness::run(&ctx, &prompt::system_for(&instructions, &toolbox, &[], Some(&layer)), &toolbox, history, "chat");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    assert!(o.text.contains("撤销了那一回改的 2 个文件"), "{}", o.text);
    assert_eq!(std::fs::read(root.join("报告.docx")).unwrap(), b"old");
    assert!(!root.join("附录.pdf").exists());
    let mut body = run::reply_body(&o, spec.label, None, &[]);
    let undone = env.fresh_round().expect("撤销本身记成这一回的改动");
    body["undo"] = serde_json::json!(undone);
    chats::add_message(&env.c.lock().unwrap(), &conv, "pith", &body, NOW).unwrap();
    // 撤销那一次撤销（界面上的「撤销」）：改好的回来
    assert_eq!(super::undo::undo(&data, &undone, false).unwrap(), super::undo::Undone::Done(2));
    assert_eq!(std::fs::read(root.join("报告.docx")).unwrap(), b"new");
    assert!(root.join("附录.pdf").is_file());
    assert!(
        data.join("snapshots").join(&p.uid).is_dir() && !data.starts_with(&root) && !root.join("snapshots").exists(),
        "快照在数据目录里，不在项目文件夹里"
    );
}

/// 引擎改 Word（出新文件）：写进项目、换掉原文件，能撤销（要装好的 engine）
#[test]
fn engine_word_writes_land_in_the_project_and_can_be_undone() {
    if !super::undo::git_for_tests() {
        return;
    }
    let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else {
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
    let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else {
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
    let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else {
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
