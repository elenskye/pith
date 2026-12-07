//! 2.0.0 第 12 期：Picky、请别的角色说一条（`decisions/0061` 第 12 期的测试清单）。

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::tests::DbEnv;
use super::{guest, run, store};
use crate::db::tests::memory_db;
use crate::gateway::{Delta, GateError, Model, Reply, Request, catalog, meter::Meter, mock::MockModel};
use crate::harness::{self, Ctx, Ending, Event, Limits, prompt, tools::Toolbox};

const NOW: &str = "2026-12-05T10:00:00.000Z";

/// 测试里共用一个模拟模型（被请的每次都是它），回头看它收到了什么
struct Shared(Arc<MockModel>);

impl Model for Shared {
    fn spec(&self) -> &'static catalog::ModelSpec {
        self.0.spec()
    }
    fn is_mock(&self) -> bool {
        true
    }
    fn send(&self, req: &Request, on: &mut dyn FnMut(Delta), cancel: &AtomicBool) -> Result<Reply, GateError> {
        self.0.send(req, on, cancel)
    }
}

/// 和 App 里的 `ChatEnv::guest` 同样的找法、同样的对话文字；模型是共用的那一个，记下请了谁用的哪个预设
struct GuestEnv {
    db: DbEnv,
    me: String,
    author: String,
    guest_model: Arc<MockModel>,
    presets: Mutex<Vec<String>>,
}

impl crate::harness::tools::Env for GuestEnv {
    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        self.db.library_search(query, limit)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        self.db.library_item(id)
    }
    fn kb_search(&self, query: &str, limit: usize, vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        self.db.kb_search(query, limit, vision)
    }
    fn kb_read(&self, req: &crate::harness::tools::KbRead) -> Result<String, String> {
        self.db.kb_read(req)
    }
    fn kb_chapter(&self, passage: i64) -> Result<(String, String), String> {
        self.db.kb_chapter(passage)
    }
    fn web_search(&self, query: &str, limit: usize) -> Result<(String, usize), String> {
        self.db.web_search(query, limit)
    }
    fn web_fetch(&self, ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        self.db.web_fetch(ask)
    }
    fn guest(&self, role: &str) -> Result<crate::harness::tools::Guest, String> {
        let c = self.db.0.lock().unwrap();
        let conv = store::get(&c, &self.me)?;
        let role = guest::find(&c, role, &self.author)?;
        self.presets.lock().unwrap().push(role.model.clone());
        let asker = store::role_get(&c, &self.author)?.name;
        Ok(crate::harness::tools::Guest { context: guest::context(&c, &conv)?, role, model: Box::new(Shared(self.guest_model.clone())), effort: None, asker })
    }
}

fn env_for(c: rusqlite::Connection, uid: &str, author: &str) -> GuestEnv {
    let spec = catalog::model("anthropic/claude-haiku-5-5").unwrap();
    GuestEnv { db: DbEnv(Mutex::new(c)), me: uid.into(), author: author.into(), guest_model: Arc::new(MockModel::with_brain(spec, harness::brain::brain())), presets: Mutex::new(Vec::new()) }
}

/// 照 App 里的一回：站主一句 → 开发版的脑子答（系统提示带能请的角色）→ 请来的先存、再存回答
fn answer(env: &GuestEnv, q: &str) -> (harness::Outcome, Vec<Event>, Request, Vec<crate::agent::usage::Call>) {
    let uid = env.me.clone();
    {
        let c = env.db.0.lock().unwrap();
        let conv = store::get(&c, &uid).unwrap();
        let you = run::you_body(&c, &std::env::temp_dir(), &conv, q, &env.author, "2026-12-05", None).unwrap();
        store::add_message(&c, &uid, "you", &you, NOW).unwrap();
    }
    let (conv, role, roles) = {
        let c = env.db.0.lock().unwrap();
        (store::get(&c, &uid).unwrap(), store::role_get(&c, &env.author).unwrap(), store::roles_list(&c).unwrap())
    };
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&crate::db::tests::temp_dir(&format!("chat-guest-{uid}")), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = AtomicBool::new(false);
    let events = Mutex::new(Vec::new());
    let sink = |e: Event| events.lock().unwrap().push(e);
    let toolbox = Toolbox::main();
    let mut system = prompt::system_for(&role, &toolbox, &[], None);
    system.push(crate::gateway::SystemBlock { text: prompt::roster(&roles, &role.uid).unwrap(), cache: true });
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: Some(&uid), env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = harness::run(&ctx, &system, &toolbox, run::history(&conv), "chat");
    let c = env.db.0.lock().unwrap();
    let mut turn = super::numbers::Turn::of(&store::get(&c, &uid).unwrap().messages, None);
    guest::save(&c, &uid, &env.author, &o.guests, &mut turn, NOW).unwrap();
    let cites = crate::kb::cite::cites(&c, &crate::kb::cite::handles(&o.text)).unwrap();
    let body = run::reply_body(&o, spec.label, None, &cites);
    run::save_reply(&c, &uid, &env.author, None, &body, NOW).unwrap();
    (o, events.into_inner().unwrap(), model.requests().remove(0), meter.ledger.all().unwrap())
}

#[test]
fn the_editor_answers_its_own_message_before_picky_and_is_skipped_next_round() {
    let c = memory_db();
    let uid = store::create(&c, "改一段", "pith", &[], None, None, NOW).unwrap();
    // 编辑指定了自己的预设
    store::role_save(&c, &store::Role { model: "ember".into(), ..store::role_get(&c, "editor").unwrap() }, NOW).unwrap();
    let env = env_for(c, &uid, "pith");
    let (o, events, first, calls) = answer(&env, "请编辑看看这段：分工受市场范围的限制");
    assert_eq!(o.ending, Ending::Done);
    // 系统提示里能请的角色是从库里取的：没有 Picky 自己
    let roster = first.system.iter().find(|b| b.text.contains("请来说一条的角色")).expect("能请的角色").text.clone();
    assert!(roster.contains("编辑") && roster.contains("审稿人") && !roster.contains("Picky"), "{roster}");
    assert_eq!(o.guests.len(), 1);
    assert!(events.iter().any(|e| matches!(e, Event::Guest(g) if g.role == "editor")));
    assert_eq!(env.presets.lock().unwrap().as_slice(), ["ember"], "用它自己的预设");
    // 被请的看得到这段对话，拿到的工具里没有 ask_role、delegate、改文件的
    let seen = env.guest_model.requests();
    let g = &seen[0];
    assert!(g.messages[0].text().contains("分工受市场范围的限制") && g.messages[0].text().contains("Picky 请你说一条"), "{}", g.messages[0].text());
    let tools: Vec<&str> = g.tools.iter().map(|t| t.name.as_str()).collect();
    for no in ["ask_role", "delegate", "write_file", "bash_run", "web_search", "ask_user", "update_plan"] {
        assert!(!tools.contains(&no), "{no} 不该给被请的：{tools:?}");
    }
    // 存成两条：编辑的在前（它自己的作者、标了请来的），Picky 的回答在后
    let c = env.db.0.lock().unwrap();
    let conv = store::get(&c, &uid).unwrap();
    let authors: Vec<&str> = conv.messages.iter().map(|m| m.author.as_str()).collect();
    assert_eq!(authors, ["you", "editor", "pith"]);
    assert!(guest::is_guest(&conv.messages[1].body) && conv.messages[1].body["askedBy"] == "pith");
    assert!(conv.messages[1].body["paragraphs"][0].as_str().unwrap().contains("我是编辑"));
    // 下一回给模型看的对话里没有它那一条（Picky 的 transcript 里有它的原话），也没有连着两条模型的
    let h = run::history(&conv);
    let all = h.iter().map(|m| m.text()).collect::<Vec<_>>().join("\n");
    assert_eq!(all.matches("我是编辑").count(), 0, "工具结果不算 text()");
    let results: usize = h.iter().flat_map(|m| &m.parts).filter(|p| matches!(p, crate::gateway::Part::ToolResult { output, .. } if output.contains("我是编辑"))).count();
    assert_eq!(results, 1, "只在请它的那一回里出现一次");
    // 账本：它那次记在这段对话上（purpose 是 chat_guest）
    let guest_calls: Vec<_> = calls.iter().filter(|c| c.purpose == "chat_guest").collect();
    assert_eq!(guest_calls.len(), 1);
    assert_eq!(guest_calls[0].conversation.as_deref(), Some(uid.as_str()));
}

#[test]
fn a_third_invitation_in_one_round_is_refused() {
    let c = memory_db();
    let uid = store::create(&c, "三位", "pith", &[], None, None, NOW).unwrap();
    let env = env_for(c, &uid, "pith");
    let (o, _, _, _) = answer(&env, "请审稿人、编辑、伴读都说说这段");
    assert_eq!(o.guests.len(), 2, "只请到两个");
    assert_eq!(o.invited, 2);
    let refused = o.turns.iter().flat_map(|m| &m.parts).filter(|p| matches!(p, crate::gateway::Part::ToolResult { output, is_error: true, .. } if output.contains("到上限"))).count();
    assert_eq!(refused, 1);
    let c = env.db.0.lock().unwrap();
    let authors: Vec<String> = store::get(&c, &uid).unwrap().messages.iter().map(|m| m.author.clone()).collect();
    assert_eq!(authors, ["you", "reviewer", "editor", "pith"]);
}

#[test]
fn roles_cannot_invite_themselves_or_unknown_ones_and_subagents_cannot_invite() {
    let c = memory_db();
    assert!(guest::find(&c, "Picky", "pith").unwrap_err().contains("你自己"));
    assert!(guest::find(&c, "pith", "pith").is_err());
    let e = guest::find(&c, "导师", "pith").unwrap_err();
    assert!(e.contains("没有叫") && e.contains("编辑") && !e.contains("Picky"), "{e}");
    assert_eq!(guest::find(&c, "「编辑」", "pith").unwrap().uid, "editor");
    // 自建的角色也能请
    let mine = store::role_save(&c, &store::Role { uid: String::new(), name: "导师".into(), mark: String::new(), line: "看大方向".into(), prompt: String::new(), model: "step".into(), avatar: String::new(), builtin: false, edited: false }, NOW).unwrap();
    assert_eq!(guest::find(&c, "导师", "pith").unwrap().uid, mine.uid);
    // 编码角色能被请，但给它的工具箱和子代理「读」的一样：没有项目的写工具
    assert_eq!(guest::find(&c, "编码", "pith").unwrap().uid, "coding");
    let sub = Toolbox::subagent();
    for no in ["ask_role", "delegate", "write_file", "edit_file", "bash_run", "conversation_read"] {
        assert!(!sub.has(no), "{no}");
    }
    // 子代理的环境请不了
    let env = DbEnv(Mutex::new(memory_db()));
    assert!(crate::harness::tools::Env::guest(&env, "编辑").is_err());
    // 提示词里没有写死角色名单
    let picky = store::role_get(&c, "pith").unwrap();
    for name in ["编辑", "审稿人", "伴读", "编码"] {
        assert!(!picky.prompt.contains(name), "{name}");
    }
    let rules = prompt::system_for(&picky, &Toolbox::main(), &[], None).iter().map(|b| b.text.clone()).collect::<String>();
    assert!(!rules.contains("审稿人") && !rules.contains("「编辑」"), "规矩里不点名");
    let roster = prompt::roster(&store::roles_list(&c).unwrap(), "pith").unwrap();
    assert!(roster.contains("导师：看大方向"));
}

#[test]
fn the_default_role_is_picky_and_old_pith_messages_still_show() {
    let c = memory_db();
    let picky = store::role_get(&c, "pith").unwrap();
    assert_eq!((picky.name.as_str(), picky.mark.as_str(), picky.avatar.as_str()), ("Picky", "P", "picky"));
    assert!(picky.prompt.contains("出处"));
    // 老对话里作者是 pith 的回答照旧在
    let uid = store::create(&c, "老对话", "pith", &[], None, None, NOW).unwrap();
    store::add_message(&c, &uid, "you", &json!({ "text": "问", "role": "pith", "sent": "问" }), NOW).unwrap();
    run::save_reply(&c, &uid, "pith", None, &json!({ "paragraphs": ["答"] }), NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(conv.role, "pith");
    assert_eq!(conv.messages[1].author, "pith");
    assert_eq!(run::history(&conv).len(), 2);
    // 以前改过默认角色（只改了模型）：名字、提示词跟着换成 Picky；改过名字的不动
    c.execute("INSERT INTO roles (uid, name, mark, line, prompt, model, position, created_at, updated_at) VALUES ('pith', 'Pith', 'P', '研究助手 · 默认', '你是站主的研究助手。什么都能问：先给结论，再给依据和编号；该用哪个技能自己挑。', 'ember', 1, ?1, ?1)", [NOW]).unwrap();
    let r = store::role_get(&c, "pith").unwrap();
    assert_eq!((r.name.as_str(), r.model.as_str(), r.avatar.as_str()), ("Picky", "ember", "picky"));
    assert!(r.prompt.contains("出处") && r.edited);
    c.execute("UPDATE roles SET name = '小 P', prompt = '我自己的' WHERE uid = 'pith'", []).unwrap();
    let r = store::role_get(&c, "pith").unwrap();
    assert_eq!((r.name.as_str(), r.prompt.as_str()), ("小 P", "我自己的"));
}

#[test]
fn a_role_keeps_the_avatar_it_picked_and_odd_keys_are_dropped() {
    let c = memory_db();
    let saved = store::role_save(&c, &store::Role { avatar: "ginkgo".into(), ..store::role_get(&c, "editor").unwrap() }, NOW).unwrap();
    assert_eq!(saved.avatar, "ginkgo");
    let odd = store::role_save(&c, &store::Role { avatar: "../x.svg".into(), ..saved }, NOW).unwrap();
    assert_eq!(odd.avatar, "editor", "不像库里的键当没挑：内置的回到自己那张");
    assert_eq!(odd.mark, "编");
}

/// 审核低 1：`@` 点名的那一回，能请的名单去掉的是在答的它（主角色 Picky 在名单上）；没点名的去掉主角色。删了的主角色照 Picky
#[test]
fn the_roster_leaves_out_whoever_is_answering() {
    let c = memory_db();
    let roster = |conv_role: &str, author: &str| prompt::roster(&store::roles_list(&c).unwrap(), &guest::asker(&c, conv_role, author).unwrap().uid).unwrap();
    let at_editor = roster("pith", "editor");
    assert!(at_editor.contains("- Picky") && !at_editor.contains("- 编辑"), "{at_editor}");
    assert_eq!(guest::find(&c, "Picky", &guest::asker(&c, "pith", "editor").unwrap().uid).unwrap().uid, "pith", "名单上的请得到");
    let main = roster("pith", "");
    assert!(!main.contains("- Picky") && main.contains("- 编辑"), "{main}");
    assert_eq!(guest::asker(&c, "删了的", "").unwrap().uid, "pith");
}

/// 审核低 2：删了的自建角色说过的话不标成 Picky；Picky 改了名，「谁请的」跟着新名字
#[test]
fn deleted_roles_are_not_passed_off_as_picky() {
    let c = memory_db();
    let uid = store::create(&c, "老对话", "pith", &[], None, None, NOW).unwrap();
    store::add_message(&c, &uid, "you", &json!({ "text": "问", "role": "pith", "sent": "问" }), NOW).unwrap();
    store::add_message(&c, &uid, "gone-role", &json!({ "paragraphs": ["删掉的角色说过的"] }), NOW).unwrap();
    let ctx = guest::context(&c, &store::get(&c, &uid).unwrap()).unwrap();
    assert!(ctx.contains(&format!("## {}\n删掉的角色说过的", guest::GONE)) && !ctx.contains("## Picky"), "{ctx}");
    store::role_save(&c, &store::Role { name: "小 P".into(), ..store::role_get(&c, "pith").unwrap() }, NOW).unwrap();
    assert_eq!(guest::asker(&c, "pith", "gone-role").unwrap().name, "小 P");
}
