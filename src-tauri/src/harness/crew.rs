//! 子代理和请来的角色（2.0.0 第 13 期从 `tools` 拆出来）：`delegate` 派的几种子代理、`ask_role` 请来的角色，
//! 它们看到的环境（`Scoped`，工具箱之外再把一道关）。

use serde_json::Value;

use super::tools::{Env, KbFound, KbRead, LibHit, Said, ToolOut, Toolbox, WebAsk, WebRead, short};
use super::{BoardItem, Ctx, Event, Limits, Step, prompt};
use crate::gateway::{Message, SystemBlock};

/// 请来的角色（`Env::guest`）
pub struct Guest {
    pub role: super::role::Role,
    pub model: Box<dyn crate::gateway::Model>,
    pub effort: Option<&'static str>,
    /// 这段对话到现在（站主说的、各角色答的），写成给它看的文字
    pub context: String,
    /// 请它的是谁（名字）
    pub asker: String,
}

/// 一回最多请几次别的角色
pub const MAX_GUESTS: usize = 2;

/// 子代理用的模型和思考多深（预设「用在哪」的「工」「审」「查和搜」三格，2.0.0 第 7、13 期）
pub struct Crew<'a> {
    pub worker: (&'a dyn crate::gateway::Model, Option<&'a str>),
    pub review: (&'a dyn crate::gateway::Model, Option<&'a str>),
    /// 「查」「搜」
    pub find: (&'a dyn crate::gateway::Model, Option<&'a str>),
}

/// 子代理是哪一种（2.0.0 第 13 期长全：查、搜、读、审、工）
#[derive(Clone, Debug, PartialEq)]
pub enum Crewed {
    /// 「查」：只查知识库、文献库
    Find,
    /// 「搜」：联网搜、取回、存快照；花钱要问站主的不搜
    Search,
    /// 「读」：读、想、写报告，不碰项目
    Read,
    /// 「审」：项目里只读（对着这一回的改动），或对着证据账核一份草稿
    Review,
    /// 「工」：只能写划给它的几块
    Work(Vec<std::path::PathBuf>),
}

impl Crewed {
    /// `delegate` 的 kind 写法
    pub fn key(&self) -> &'static str {
        match self {
            Crewed::Find => "find",
            Crewed::Search => "search",
            Crewed::Read => "read",
            Crewed::Review => "review",
            Crewed::Work(_) => "work",
        }
    }

    /// 中文的一个字（给站主看）
    pub fn verb(&self) -> &'static str {
        match self {
            Crewed::Find => "查",
            Crewed::Search => "搜",
            Crewed::Read => "读",
            Crewed::Review => "审",
            Crewed::Work(_) => "改",
        }
    }

    /// 能放到后台的（查、搜、读）
    pub fn of_background(kind: &str) -> Option<Crewed> {
        match kind {
            "find" => Some(Crewed::Find),
            "search" => Some(Crewed::Search),
            "read" => Some(Crewed::Read),
            _ => None,
        }
    }

    /// 它的工具箱（`v4a`：GPT 这一家，「工」改几处用 V4A）
    pub fn toolbox(&self, v4a: bool) -> Toolbox {
        match self {
            Crewed::Find => Toolbox::finder(),
            Crewed::Search => Toolbox::searcher(),
            Crewed::Read => Toolbox::subagent(),
            Crewed::Review => Toolbox::reviewer(),
            Crewed::Work(_) => Toolbox::worker(v4a),
        }
    }
}

/// 「搜」碰到花钱要先问站主的（超门槛、算不出价）：不搜，交回这一句开头的话，主对话去问
pub const OVER_THRESHOLD: &str = "超门槛，没搜";

/// 子代理看到的环境（几种都包这一层，工具箱之外再把一道关）：不问站主、不起项目、不再派。
/// 只有「搜」上网搜、让付费的服务代取网页（花钱要先问站主的不搜，交回一句让主对话问）；别的不上网搜，取网页只在本机取。
/// 项目工具照它是哪一种：「工」只能写划给它的几块、不弹卡，「审」只有读的五个，别的没有。别的照主对话的
pub struct Scoped<'a> {
    pub inner: &'a dyn Env,
    pub kind: Crewed,
}

/// 只转发子代理用得着的。`spend_ok`、`change_*`、`ask`、`guest`、`background`、`crew`、`report_write` 这些故意不转发：
/// 走 `Env` 的默认值（不放行、报错、没有），子代理花不了钱、改不了库、问不了站主、请不了角色、派不了活。别「补全」它们
impl Env for Scoped<'_> {
    fn plugins_off(&self) -> Vec<String> {
        self.inner.plugins_off()
    }
    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<LibHit>, String> {
        self.inner.library_search(query, limit)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        self.inner.library_item(id)
    }
    fn kb_search(&self, query: &str, limit: usize, vision: bool) -> Result<KbFound, String> {
        self.inner.kb_search(query, limit, vision)
    }
    fn kb_read(&self, req: &KbRead) -> Result<String, String> {
        self.inner.kb_read(req)
    }
    fn kb_chapter(&self, passage: i64) -> Result<(String, String), String> {
        self.inner.kb_chapter(passage)
    }
    fn web_search(&self, query: &str, limit: usize) -> Result<(String, usize), String> {
        if self.kind != Crewed::Search {
            return Err("这个子代理不上网搜：要搜什么写进报告，让主对话去搜。".into());
        }
        self.inner.web_search_quiet(query, limit).map_err(|e| if crate::web::asks_first(&e) { format!("{OVER_THRESHOLD}：「{}」。{e} 把这一句原样写进报告，主对话会问站主。", query.trim()) } else { e })
    }
    fn web_search_quiet(&self, query: &str, limit: usize) -> Result<(String, usize), String> {
        self.web_search(query, limit)
    }
    fn web_fetch(&self, ask: &WebAsk) -> Result<WebRead, String> {
        let local = ask.local || self.kind != Crewed::Search;
        self.inner.web_fetch(&WebAsk { local, ..ask.clone() })
    }
    fn web_find(&self, url: &str, query: &str, under: Option<&str>, max_hits: usize) -> Result<(String, String), String> {
        if self.kind == Crewed::Search {
            return self.inner.web_find(url, query, under, max_hits);
        }
        self.inner.web_find_local(url, query, under, max_hits)
    }
    fn web_find_local(&self, url: &str, query: &str, under: Option<&str>, max_hits: usize) -> Result<(String, String), String> {
        self.inner.web_find_local(url, query, under, max_hits)
    }
    fn engine(&self, name: &str, input: &Value, vision: bool) -> Result<Said, String> {
        match self.kind {
            Crewed::Find | Crewed::Search => Err(format!("这里用不了 {name}。")),
            _ => self.inner.engine(name, input, vision),
        }
    }
    fn skill(&self, name: &str) -> Result<String, String> {
        self.inner.skill(name)
    }
    fn project(&self, name: &str, input: &Value, vision: bool) -> Result<crate::project::handoff::Said, String> {
        match &self.kind {
            Crewed::Work(only) => self.inner.project_scoped(name, input, vision, only),
            Crewed::Review if WORKER_PROJECT[..5].contains(&name) => self.inner.project(name, input, vision),
            _ => Err(format!("这里用不了 {name}。")),
        }
    }
    fn project_layer(&self) -> Option<String> {
        self.inner.project_layer()
    }
}

/// 「工」能用的项目工具；前五个只读，「审」也有
pub const WORKER_PROJECT: [&str; 8] = ["list_directory", "read_file", "find_files", "search_text", "read_notebook", "write_file", "write_patch", "bash_run"];

/// 「工」最多几轮
pub const WORK_ROUNDS: usize = 32;

/// 子代理交回的报告最多这么长（太长的截断，主对话的上下文不被撑爆）
pub const REPORT_CHARS: usize = 8000;

/// `delegate` 的参数
pub(super) struct Brief<'a> {
    pub kind: &'a str,
    pub title: &'a str,
    pub task: &'a str,
    pub materials: &'a str,
    pub paths: &'a [String],
    /// 「审」：一份草稿（对着证据账核）
    pub draft: &'a str,
    /// 查、搜、读：放到后台
    pub background: bool,
    /// 程序交给它的原文（`chapter` 的整章）里的编号
    pub given: &'a [crate::kb::cite::Handle],
}

/// 派到后台的一件（`Env::background`，2.0.0 第 13 期）
#[derive(Clone, Debug, PartialEq)]
pub struct TaskAsk {
    pub kind: Crewed,
    pub title: String,
    /// 交给它的事（站主看的那一句）
    pub task: String,
    /// 发给它的整段（任务、材料）
    pub ask: String,
    /// 程序交给它的原文（整章）里的编号：它没再读也算读过（`report_of`）
    pub given: Vec<crate::kb::cite::Handle>,
}

/// 子代理跑一回：包上 `Scoped`，照它是哪一种给工具箱和规矩。`ctx` 的模型、思考、sink 已经是它自己的；
/// 后台的活（`chat::tasks`）也走这里
pub fn run_crew(ctx: &Ctx, kind: Crewed, ask: String, layer: Option<&str>, purpose: &str) -> super::Outcome {
    run_crew_with(ctx, kind, ask, layer, purpose, false)
}

/// 同上；`long`：放到后台的长活，多一个 `update_plan`，每轮最后附上它的清单（前台的子代理不这样）
pub fn run_crew_with(ctx: &Ctx, kind: Crewed, ask: String, layer: Option<&str>, purpose: &str, long: bool) -> super::Outcome {
    let mut toolbox = kind.toolbox(ctx.model.spec().provider == crate::gateway::Provider::Openai).without_plugins(&ctx.env.plugins_off());
    if long {
        toolbox = toolbox.with_tool("update_plan");
    }
    let rounds = if matches!(kind, Crewed::Work(_)) { WORK_ROUNDS.max(ctx.limits.sub_rounds) } else { ctx.limits.sub_rounds };
    let draft = matches!(kind, Crewed::Review) && ask.contains(DRAFT_MARK);
    let mut system: Vec<SystemBlock> = prompt::crew_system(kind.key(), &toolbox, layer, draft);
    if long {
        system.push(SystemBlock { text: prompt::LONG_RULES.into(), cache: true });
    }
    let scoped = Scoped { inner: ctx.env, kind };
    let sub = Ctx { env: &scoped, strong: None, limits: Limits { rounds, recite: long, ..ctx.limits }, ..*ctx };
    super::run(&sub, &system, &toolbox, vec![Message::user(ask)], purpose)
}

/// 「审」核草稿时，给它的那一段的开头
pub const DRAFT_MARK: &str = "要核的草稿：";

/// 子代理交回的报告：它这一回没真读到的编号去掉（复述的、记错的、编的，都不能当读过带回主对话；`given` 是程序交给它的整章里的）；太长截掉
pub fn report_of(o: &super::Outcome, given: &[crate::kb::cite::Handle]) -> String {
    let mut read: std::collections::HashSet<crate::kb::cite::Handle> = crate::report::seen_in(&o.turns).handles;
    read.extend(given.iter().copied());
    let report = crate::kb::cite::retain(o.text.trim(), |h| read.contains(&h)).trim().to_string();
    if report.chars().count() > REPORT_CHARS {
        format!("{}……（报告太长，后面截掉了）", report.chars().take(REPORT_CHARS).collect::<String>())
    } else {
        report
    }
}

/// 派一个子代理，看不到主对话；它的步骤收在派它的这一格下面，花的钱算进这一回。
/// - `find`（查）、`search`（搜）：「查和搜」那一格的模型（2.0.0 第 13 期）；查只有知识库、文献库，搜只有联网的；
/// - `read`：强一档的模型、只读的工具；
/// - `work`（「工」，2.0.0 第 7 期）：「工」那一格的模型，项目里读、写、跑命令，只能写划给它的几块；
/// - `review`（「审」）：「审」那一格的模型，只读，拿到这一回到现在的改动；给了 `draft` 就对着这段对话的证据账核这份草稿。
///
/// 查、搜、读可以 `background`：交给 `Env::background`，这一格马上交回一句
pub(super) fn delegate(ctx: &Ctx, b: &Brief, seq: usize) -> ToolOut {
    let (kind, task) = (b.kind, b.task);
    if task.is_empty() {
        return ToolOut::error("要写清楚 task：让子代理做什么。");
    }
    let title = if b.title.is_empty() { short(task, 16) } else { b.title.to_string() };
    let draft = b.draft.trim();
    if !draft.is_empty() && kind != "review" {
        return ToolOut::error("draft 只给 kind=review：让「审」对着这段对话读过的原文核一份草稿。");
    }
    let mut ask = format!("任务：{task}");
    if !b.materials.is_empty() {
        ask.push_str(&format!("\n\n材料：\n{}", b.materials));
    }
    if b.background {
        let Some(k) = Crewed::of_background(kind) else {
            return ToolOut::error("只有 find、search、read 能放到后台；「审」「工」要在这一回里做完。");
        };
        let verb = k.verb();
        return match ctx.env.background(&TaskAsk { kind: k, title: title.clone(), task: task.to_string(), ask, given: b.given.to_vec() }) {
            Ok(said) => ToolOut::ok(said, Step::new("bg", format!("派到后台{verb}：{}", short(&title, 20)))),
            Err(e) => ToolOut::error(e),
        };
    }
    let id = format!("s{seq}");
    let crew = ctx.env.crew();
    let fallback = ctx.strong.unwrap_or((ctx.model, ctx.effort));
    let (model, effort) = match (kind, crew.as_ref()) {
        ("work", Some(c)) => c.worker,
        ("review", Some(c)) => c.review,
        ("find" | "search", Some(c)) => c.find,
        ("work", None) => return ToolOut::error("「工」只在项目里的对话能派。"),
        ("review" | "find" | "search", None) => (ctx.model, ctx.effort),
        _ => fallback,
    };
    // 「工」：划给它的几块（真身）；「审」：这一回到现在的改动，或者一份草稿和证据账
    let crewed = match kind {
        "work" => {
            let only = match ctx.env.work_areas(b.paths) {
                Ok(a) if !a.is_empty() => a,
                Ok(_) => return ToolOut::error("派「工」要写 paths：划给它能改的文件或文件夹（相对主文件夹）。"),
                Err(e) => return ToolOut::error(e),
            };
            ask.push_str(&format!("\n\n你能改的（别处改不了）：\n{}", b.paths.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n")));
            Crewed::Work(only)
        }
        "review" if !draft.is_empty() => {
            let ledger = match ctx.env.evidence() {
                Ok(l) => l,
                Err(e) => return ToolOut::error(e),
            };
            ask.push_str(&format!("\n\n{DRAFT_MARK}\n\n{draft}\n\n这段对话读过的原文（证据账，编号照草稿里的写法）：\n\n{}", if ledger.trim().is_empty() { "（账上还是空的：这段对话还没读过带编号的原文。）" } else { ledger.trim() }));
            Crewed::Review
        }
        "review" => {
            match ctx.env.round_diff() {
                Ok(d) => ask.push_str(&format!("\n\n这一回到现在的改动：\n\n```diff\n{d}\n```")),
                Err(e) => return ToolOut::error(e),
            }
            Crewed::Review
        }
        "find" => Crewed::Find,
        "search" => Crewed::Search,
        "read" => Crewed::Read,
        other => return ToolOut::error(format!("没有 kind={other} 的子代理：find、search、read、review、work 里挑一个。")),
    };
    let verb = crewed.verb();
    let parent = ctx.sink;
    let board = matches!(kind, "work" | "review");
    let item = |status: &str| BoardItem { id: id.clone(), kind: kind.into(), title: title.clone(), paths: b.paths.to_vec(), status: status.into() };
    if board {
        parent(Event::Board(item("running")));
    }
    // 先露出这一格，它的步骤接在下面
    let announce = Step::new("bg", format!("请{}{verb}：{}", model.spec().label, short(&title, 20)));
    parent(Event::Step(announce.clone()));
    let sub_id = id.clone();
    let sink = move |e: Event| {
        if let Event::Step(mut s) = e {
            s.sub = Some(sub_id.clone());
            parent(Event::Step(s));
        }
    };
    let sub = Ctx { model, effort, sink: &sink, ..*ctx };
    let o = run_crew(&sub, crewed, ask, ctx.env.project_layer().as_deref(), "chat_subagent");
    let report = report_of(&o, b.given);
    let failed = report.is_empty();
    let note = o.why();
    let who = match kind {
        "work" => "「工」".to_string(),
        "review" => "「审」".to_string(),
        _ => format!("「{verb}」的子代理"),
    };
    let output = if failed { format!("{who}「{title}」没有交回报告。{note}") } else { format!("{who}「{title}」交回的报告：\n\n{report}") };
    let mut r = ToolOut::ok(output, announce);
    r.announced = true;
    r.is_error = failed;
    r.cost_usd = o.cost_usd;
    r.tokens = o.tokens;
    r.sub_steps = o.steps.into_iter().map(|mut s| {
        s.sub = Some(id.clone());
        s
    }).collect();
    if board {
        let done = item(if failed { "failed" } else { "done" });
        parent(Event::Board(done.clone()));
        r.board = Some(done);
    }
    r
}

/// 请一个角色说一条（2.0.0 第 12 期）：它看这段对话（写成文字），用自己的提示词和模型答 `question`；工具和子代理「读」的一样
/// （只读、不上网搜、取网页只在本机、没有项目工具、不能再请别人、不派子代理），花的钱算进这一回。
/// 它答的存成它自己的一条（`ToolOut::guest`），给模型的结果是它的原话
pub(super) fn guest(ctx: &Ctx, role: &str, question: &str, seq: usize) -> ToolOut {
    if question.is_empty() {
        return ToolOut::error("要写 question：请它看什么、答什么。");
    }
    let g = match ctx.env.guest(role) {
        Ok(g) => g,
        Err(e) => return ToolOut::error(e),
    };
    let name = g.role.name.clone();
    let id = format!("g{seq}");
    let parent = ctx.sink;
    let announce = Step::new("bg", format!("请{name}说一条"));
    parent(Event::Step(announce.clone()));
    let sub_id = id.clone();
    let sink = move |e: Event| {
        if let Event::Step(mut s) = e {
            s.sub = Some(sub_id.clone());
            parent(Event::Step(s));
        }
    };
    let scoped = Scoped { inner: ctx.env, kind: Crewed::Read };
    let toolbox = Toolbox::subagent().without_plugins(&ctx.env.plugins_off());
    let sub = Ctx {
        model: g.model.as_ref(),
        effort: g.effort,
        strong: None,
        meter: ctx.meter,
        conversation: ctx.conversation,
        env: &scoped,
        cancel: ctx.cancel,
        sink: &sink,
        limits: Limits { rounds: ctx.limits.sub_rounds, ..ctx.limits },
    };
    let system = prompt::guest_system(&g.role, &toolbox, &g.asker);
    let ask = format!("{}

---

{} 请你说一条：{question}", g.context.trim(), g.asker);
    let o = super::run(&sub, &system, &toolbox, vec![Message::user(ask)], "chat_guest");
    let text = o.text.trim().to_string();
    let failed = text.is_empty();
    let output = if failed { format!("「{name}」没答出来。{}", o.why()) } else { format!("「{name}」答：\n\n{text}") };
    let mut r = ToolOut::ok(output, announce);
    r.announced = true;
    r.is_error = failed;
    r.cost_usd = o.cost_usd;
    r.tokens = o.tokens;
    r.sub_steps = o.steps.iter().cloned().map(|mut s| {
        s.sub = Some(id.clone());
        s
    }).collect();
    if !failed {
        r.guest = Some(super::GuestReply { role: g.role.uid.clone(), name, model: g.model.spec().label.to_string(), text, steps: o.steps, turns: o.turns, ending: o.ending });
    }
    r
}

/// `delegate` 的 paths
pub(super) fn paths_of(input: &Value) -> Vec<String> {
    input["paths"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()).unwrap_or_default()
}
