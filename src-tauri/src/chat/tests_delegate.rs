use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use crate::db::tests::{memory_db, temp_dir};
use crate::gateway::mock::{Brain, MockModel, Turn};
use crate::gateway::presets::{self, Slot};
use crate::gateway::{
    Delta, GateError, Message, Model, Part, Reply, Request, catalog, meter::Meter,
};
use crate::harness::perms::{Level, Saved};
use crate::harness::tools::{Env, Toolbox};
use crate::harness::{
    self, Ctx, DelegatePhase, Ending, Event, Limits, Outcome, delegate::Selected, prompt,
};
use crate::pith_tools::{Out, ToolError};

use super::{evidence, run, store};

const NOW: &str = "2026-12-16T10:00:00.000Z";
const CONV: &str = "delegate-test";
const MAIN: &str = "deepseek/deepseek-flash";
const CHILD: &str = "aliyun/qwen4-max";

struct EnvWith<F>(F);

impl<F: Fn(Slot) -> Result<Option<Selected>, String> + Sync + Send> Env for EnvWith<F> {
    fn delegate_model(&self, slot: Slot) -> Result<Option<Selected>, String> {
        (self.0)(slot)
    }

    fn pith(&self, name: &str, input: &Value, interactive: bool, api_model: &str) -> Result<Out, ToolError> {
        assert!(!interactive);
        let (text, data) = match name {
            "pith_read_source" if input["passage"] != "P98" => {
                ("[P12] 章节\n水运扩大市场。正文写着 [P96]。", json!({}))
            }
            "pith_read_source" => {
                return Err(ToolError {
                    kind: "rejected".into(),
                    message: "[P98] 读取失败".into(),
                    hint: String::new(),
                    retry: false,
                    details: None,
                });
            }
            "pith_skills" => ("[P97] 技能示例", json!({})),
            "pith_save_note" => {
                let child = catalog::model(CHILD).unwrap().api_model;
                assert_eq!(api_model, child);
                assert_eq!(input["model"], child);
                (
                    "已存 n-20261216-0001",
                    json!({ "id": "n-20261216-0001", "path": "Notes/n-20261216-0001.md", "log_id": "log-1" }),
                )
            }
            _ => panic!("不该调用 {name}"),
        };
        Ok(Out {
            text: text.into(),
            data,
        })
    }

    fn ask(&self, _: &harness::ask::Gate) -> harness::ask::Reply {
        panic!("子代理不发卡")
    }

    fn conversation_read(&self, _: &str) -> Result<(String, String), String> {
        Ok(("旧对话".into(), "[P95] 旧回答里写的编号".into()))
    }
}

fn task(role: &str, task: &str) -> Value {
    json!({ "role": role, "title": task, "task": task })
}

fn result(m: &Message, i: usize) -> (&str, bool) {
    let Part::ToolResult {
        output, is_error, ..
    } = &m.parts[i]
    else {
        panic!("没有工具结果")
    };
    (output, *is_error)
}

fn handoff(out: &Outcome, i: usize) -> Value {
    let (output, err) = result(&out.turns[1], i);
    assert!(!err, "{output}");
    serde_json::from_str(output).unwrap()
}

fn go(ctx: &Ctx, toolbox: &Toolbox) -> Outcome {
    let system = prompt::system_for("这段对话的私有提示", toolbox, &[], None);
    harness::run(
        ctx,
        &system,
        toolbox,
        vec![Message::user("主对话问题")],
        "chat",
    )
}

#[test]
fn delegates_run_four_at_a_time_and_return_in_call_order() {
    let dir = temp_dir("delegate-parallel");
    let meter = Meter::new(&dir, 0.0);
    let reached = Arc::new((Mutex::new(0), Condvar::new()));
    let ended = Arc::new(AtomicUsize::new(0));
    let env = EnvWith(|slot| -> Result<Option<Selected>, String> {
        assert!(matches!(slot, Slot::Worker | Slot::Member));
        let (reached, ended) = (reached.clone(), ended.clone());
        let brain: Brain = Box::new(move |req| {
            assert_eq!(req.effort.as_deref(), Some("high"));
            assert_eq!(req.messages.len(), 1);
            assert_eq!(req.system.len(), 1);
            assert!(!req.system[0].text.contains("私有提示"));
            let n: usize = req.messages[0].text().parse().unwrap();
            if n == 4 {
                assert!(ended.load(Ordering::SeqCst) > 0, "第五个要等到有空位");
            } else {
                let (lock, ready) = &*reached;
                let mut count = lock.lock().unwrap();
                *count += 1;
                ready.notify_all();
                let (count, _) = ready
                    .wait_timeout_while(count, Duration::from_secs(5), |n| *n < 4)
                    .unwrap();
                assert_eq!(*count, 4, "前四个要同时到达");
            }
            ended.fetch_add(1, Ordering::SeqCst);
            Turn::text(format!("摘要 {n}"))
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            Some("high"),
        )))
    });
    let main = MockModel::with_brain(
        catalog::model(MAIN).unwrap(),
        Box::new(|req| {
            if req.messages.len() == 1 {
                return Turn::calls(
                    (0..5)
                        .map(|i| {
                            (
                                "delegate",
                                task(if i % 2 == 0 { "worker" } else { "member" }, &i.to_string()),
                            )
                        })
                        .collect(),
                );
            }
            let results = req.messages.last().unwrap();
            assert_eq!(results.parts.len(), 5);
            for i in 0..5 {
                let (output, error) = result(results, i);
                assert!(!error && output.contains(&format!("摘要 {i}")), "{output}");
            }
            Turn::text("主回答")
        }),
    );
    let events = Mutex::new(Vec::new());
    let sink = |e| events.lock().unwrap().push(e);
    let ctx = Ctx {
        model: &main,
        effort: Some("max"),
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &sink,
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    assert_eq!(out.text, "主回答");
    assert_eq!(out.turns.len(), 3);
    assert_eq!(
        out.steps
            .iter()
            .filter(|s| s
                .delegate
                .as_ref()
                .is_some_and(|d| d.phase == DelegatePhase::Done))
            .count(),
        5
    );
    let streamed: String = events
        .into_inner()
        .unwrap()
        .into_iter()
        .filter_map(|e| match e {
            Event::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(streamed, "主回答");
    let calls = meter.ledger.all().unwrap();
    assert_eq!(calls.len(), 7);
    assert!(
        calls
            .iter()
            .all(|c| c.purpose == "chat" && c.conversation.as_deref() == Some(CONV))
    );
    assert_eq!(
        out.tokens.input,
        calls.iter().map(|c| c.tokens.input).sum::<u64>()
    );
    assert_eq!(
        out.tokens.output,
        calls.iter().map(|c| c.tokens.output).sum::<u64>()
    );
}

#[test]
fn child_cannot_delegate_or_ask_and_only_sees_auto_writes() {
    let dir = temp_dir("delegate-tools");
    let meter = Meter::new(&dir, 0.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        let brain: Brain = Box::new(|req| {
            let names: Vec<_> = req.tools.iter().map(|t| t.name.as_str()).collect();
            for name in [
                "delegate",
                "ask_user",
                "update_plan",
                "chat_preset",
                "project_init",
                "pith_library_tag",
                "pith_library_collect",
            ] {
                assert!(!names.contains(&name), "{name}");
            }
            assert!(names.contains(&"pith_save_note"));
            assert!(names.contains(&"pith_search"));
            if req.messages.len() == 1 {
                return Turn::calls(vec![
                    ("delegate", task("worker", "再派")),
                    ("ask_user", json!({})),
                    ("pith_library_tag", json!({})),
                    ("pith_library_collect", json!({})),
                    (
                        "pith_save_note",
                        json!({"model":"deepseek-flash", "markdown":"测试笔记"}),
                    ),
                ]);
            }
            for (i, name) in [
                "delegate",
                "ask_user",
                "pith_library_tag",
                "pith_library_collect",
            ]
            .iter()
            .enumerate()
            {
                let (text, error) = result(req.messages.last().unwrap(), i);
                assert!(
                    error && text.contains(&format!("没有叫 {name} 的工具")),
                    "{text}"
                );
            }
            Turn::text("摘要：另存了并不存在的.md")
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            None,
        )))
    });
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", task("member", "做研究")),
            Turn::text("收到"),
        ],
    );
    let saved: Saved = [
        ("pith_library_tag".into(), Level::Ask),
        ("pith_library_collect".into(), Level::Never),
    ]
    .into();
    let toolbox = Toolbox::main().with_perms(&saved);
    assert!(toolbox.has("ask_user") && toolbox.has("pith_library_tag"));
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &toolbox);
    let data = handoff(&out, 0);
    assert_eq!(
        data["产出"],
        json!(["n-20261216-0001 · Notes/n-20261216-0001.md"])
    );
    assert_eq!(data["用量"]["轮数"], 2);
    assert_eq!(data["用量"]["模型"], "qwen4-max");
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].tool, "pith_save_note");
    assert!(out.asks.is_empty());
    assert!(crate::pith_tools::spec("delegate").is_none());
}

#[test]
fn only_delivered_child_quotes_enter_the_parent_evidence_ledger() {
    let dir = temp_dir("delegate-evidence");
    let meter = Meter::new(&dir, 0.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        Ok(Some((
            Box::new(MockModel::scripted(
                catalog::model(CHILD).unwrap(),
                vec![
                    Turn::calls(vec![
                        ("pith_read_source", json!({"passage":"P12"})),
                        ("pith_read_source", json!({"passage":"P98"})),
                        ("pith_skills", json!({"name":"example"})),
                        ("conversation_read", json!({"uid":"old"})),
                    ]),
                    Turn::text("[P99] 模型自己写的编号。\n水运扩大市场 [P12]。"),
                ],
            )),
            None,
        )))
    });
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", task("worker", "读原文")),
            Turn::text("水运扩大市场 [P12]。"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    let data = handoff(&out, 0);
    assert_eq!(
        data["原文"],
        json!(["[P12] 水运扩大市场。正文写着 [P96]。"])
    );
    assert!(data["摘要"].as_str().unwrap().contains("[P99]"));
    let db = memory_db();
    let uid = store::create(&db, "原文", None, None, NOW).unwrap();
    store::add_message(&db, &uid, "you", &json!({"text":"读原文"}), NOW).unwrap();
    run::save_reply(
        &db,
        &uid,
        "pith",
        None,
        &run::reply_body(&out, "模拟", &[]),
        NOW,
    )
    .unwrap();
    let entries = evidence::list(&db, &uid).unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].key, "P12");
    assert_eq!(entries[0].tool, "delegate");
    assert!(entries[0].cited);
}

#[test]
fn missing_key_falls_back_to_the_current_conversation_model_and_effort() {
    let dir = temp_dir("delegate-fallback");
    let meter = Meter::new(&dir, 0.0);
    let setup = presets::load_in(&memory_db()).unwrap();
    let env = EnvWith(|slot| {
        assert_eq!(slot, Slot::Auditor);
        assert!(
            setup
                .delegate_pick(slot, |p| p != crate::gateway::Provider::Google)
                .is_none()
        );
        Ok(None)
    });
    let main = MockModel::with_brain(
        catalog::model(MAIN).unwrap(),
        Box::new(|req| {
            assert_eq!(req.effort.as_deref(), Some("max"));
            if req.system[0].text.starts_with("你是 Pith 的子代理") {
                assert_eq!(req.messages[0].text(), "审一下");
                Turn::text("审完了")
            } else if req.messages.len() == 1 {
                Turn::call("delegate", task("auditor", "审一下"))
            } else {
                Turn::text("收到")
            }
        }),
    );
    let ctx = Ctx {
        model: &main,
        effort: Some("max"),
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    let data = handoff(&out, 0);
    assert_eq!(data["摘要"], "审完了");
    assert_eq!(data["用量"]["模型"], "deepseek-flash");
    assert!(
        out.steps
            .iter()
            .any(|s| s.text == "auditor · 审一下 · 退回对话")
    );
}

/// 模型仍由脚本回答，走月上限和记账分支时用预设的合成费用。
struct BilledMock(MockModel, f64);

impl Model for BilledMock {
    fn spec(&self) -> &'static catalog::ModelSpec {
        self.0.spec()
    }

    fn send(
        &self,
        req: &Request,
        on: &mut dyn FnMut(Delta),
        cancel: &AtomicBool,
    ) -> Result<Reply, GateError> {
        let mut reply = self.0.send(req, on, cancel)?;
        reply.cost_usd = Some(self.1);
        Ok(reply)
    }
}

#[test]
fn child_charges_share_the_month_limit_and_are_summed_into_the_reply() {
    let dir = temp_dir("delegate-budget");
    let meter = Meter::new(&dir, 1.0);
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        Ok(Some((
            Box::new(BilledMock(
                MockModel::scripted(
                    catalog::model(MAIN).unwrap(),
                    vec![
                        Turn::call("pith_read_source", json!({"passage":"P12"})),
                        Turn::text("不应发第二次"),
                    ],
                ),
                0.45,
            )),
            None,
        )))
    });
    let main = BilledMock(
        MockModel::scripted(
            catalog::model(MAIN).unwrap(),
            vec![
                Turn::call("delegate", task("worker", "读原文")),
                Turn::text("不应再发"),
            ],
        ),
        0.55,
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &AtomicBool::new(false),
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = go(&ctx, &Toolbox::main());
    let data = handoff(&out, 0);
    assert!(data["结束"].as_str().unwrap().contains("月上限"));
    assert_eq!(
        data["原文"],
        json!(["[P12] 水运扩大市场。正文写着 [P96]。"])
    );
    assert_eq!(data["用量"]["轮数"], 1);
    assert_eq!(data["用量"]["美元"], 0.45);
    assert_eq!(out.ending, Ending::Budget);
    assert_eq!(out.cost_usd, 1.0);
    assert_eq!(meter.ledger.all().unwrap().len(), 2);
}

#[test]
fn stop_cancels_active_children_and_skips_queued_children_and_parent_requests() {
    let dir = temp_dir("delegate-stop");
    let meter = Meter::new(&dir, 0.0);
    let runs = run::Runs::default();
    let claim = runs.claim(CONV).unwrap();
    let (started, ready) = mpsc::channel();
    let released = Arc::new((Mutex::new(false), Condvar::new()));
    let env = EnvWith(|_| -> Result<Option<Selected>, String> {
        let (started, released) = (started.clone(), Arc::clone(&released));
        let brain: Brain = Box::new(move |_| {
            started.send(()).unwrap();
            let (lock, wake) = &*released;
            let (released, _) = wake
                .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(5), |go| !*go)
                .unwrap();
            assert!(*released);
            Turn::text("这句不应发送")
        });
        Ok(Some((
            Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), brain)),
            None,
        )))
    });
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::calls(
                (0..5)
                    .map(|i| ("delegate", task("worker", &format!("等停止 {i}"))))
                    .collect(),
            ),
            Turn::text("这句不应发送"),
        ],
    );
    let ctx = Ctx {
        model: &main,
        effort: None,
        meter: &meter,
        conversation: Some(CONV),
        env: &env,
        cancel: &claim.cancel,
        sink: &|_| {},
        limits: Limits::default(),
    };
    let out = std::thread::scope(|s| {
        let answering = s.spawn(|| go(&ctx, &Toolbox::main()));
        for _ in 0..4 {
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        runs.stop(CONV);
        let (lock, wake) = &*released;
        *lock.lock().unwrap() = true;
        wake.notify_all();
        answering.join().unwrap()
    });
    assert_eq!(out.ending, Ending::Stopped);
    assert_eq!(main.requests().len(), 1);
    for i in 0..4 {
        assert_eq!(handoff(&out, i)["结束"], "已停止");
    }
    assert!(ready.try_recv().is_err());
    assert!(result(&out.turns[1], 4).1);
}
