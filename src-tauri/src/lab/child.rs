//! 检查器的子进程（`pith --lab-check`）：从标准输入收一行任务，把代码在裸的 JavaScriptCore 里跑一遍，
//! 逐行说看到了什么。不碰文件、网络、数据库；死循环和疯长由父进程结束整个进程。

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};

use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use super::check::{Found, Job, Said, Seen, Shot, Wrong, version, view};
use super::jsc::{CANVAS, Context, Thrown, Value};
use super::{RUNNER, svg};

struct Mouth(String);

impl Mouth {
    fn say(&self, said: &Said) {
        let mut out = std::io::stdout().lock();
        // 写不出去就是那边没了
        if writeln!(out, "{} {}", self.0, serde_json::to_string(said).unwrap_or_default()).and_then(|()| out.flush()).is_err() {
            std::process::exit(3);
        }
    }
}

pub fn main() {
    let mut input = std::io::BufReader::new(std::io::stdin());
    let mut line = String::new();
    let job = input.read_line(&mut line).ok().and_then(|_| serde_json::from_str::<Job>(&line).ok());
    // 看不懂任务：多半是旧的那边在叫新的，照样报上版本
    let Some(job) = job else {
        let token = serde_json::from_str::<Json>(&line).ok().and_then(|j| Some(j["token"].as_str()?.to_string()));
        if let Some(token) = token {
            Mouth(token).say(&Said::Ready { version: version().into() });
        }
        std::process::exit(2);
    };
    // 那边没了（标准输入断开）就跟着退，算到一半也退
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut input, &mut std::io::sink());
        std::process::exit(3);
    });
    let mouth = Mouth(job.token.clone());
    mouth.say(&Said::Ready { version: version().into() });
    if job.version == version() {
        work(&job, &mouth);
    }
    std::process::exit(0);
}

fn wrong(thrown: Thrown) -> Wrong {
    Wrong { line: thrown.line, message: thrown.message }
}

/// 载好代码的一个新上下文
struct Loaded {
    ctx: Context,
    lab: Value,
}

fn load(job: &Job) -> Result<Loaded, Vec<Wrong>> {
    let one = |t: Thrown| vec![wrong(t)];
    let ctx = Context::new();
    let lab = ctx.eval(RUNNER, "runner.js").map_err(one)?;
    let setup = serde_json::json!({ "seed": job.seed, "rounds": job.rounds }).to_string();
    ctx.call(lab, "setup", &[&setup]).map_err(one)?;
    ctx.eval(&job.canvas, CANVAS).map_err(one)?;
    let picker = ctx.read_text(lab, "picker").map_err(one)?;
    let functions = ctx.eval(&picker, "picker").map_err(one)?;
    let missing: Vec<String> = serde_json::from_str(&ctx.give(lab, "bind", functions).map_err(one)?).unwrap_or_default();
    let needed: &[&str] = if job.rounds { &["init", "step", "draw"] } else { &["compute", "draw"] };
    let lacks: Vec<Wrong> = needed.iter().filter(|n| missing.iter().any(|m| m == *n))
        .map(|n| Wrong { line: 0, message: format!("顶层没有函数 {n}") }).collect();
    if lacks.is_empty() { Ok(Loaded { ctx, lab }) } else { Err(lacks) }
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// 一个用例跑完看到的，和每一处之前全部 `state` 的摘要
struct Result1 {
    seen: Vec<Seen>,
    trail: Vec<String>,
    wrong: Vec<Wrong>,
}

fn shoot(on: &Loaded, job: &Job, shot: &Shot) -> Result1 {
    let (ctx, lab) = (&on.ctx, on.lab);
    let mut out = Result1 { seen: Vec::new(), trail: Vec::new(), wrong: Vec::new() };
    let mut trail = Sha256::new();
    let mut state = match ctx.call(lab, "begin", &[&shot.values, &shot.step.to_string()]) {
        Ok(state) => state,
        Err(e) => {
            out.wrong.push(wrong(e));
            return out;
        }
    };
    trail.update(state.as_bytes());
    let mut round = 0;
    for look in &shot.looks {
        while round < look.round {
            round += 1;
            state = match ctx.call(lab, "advance", &[&state, &shot.values, &round.to_string()]) {
                Ok(state) => state,
                Err(mut e) => {
                    e.message.push_str(&format!("，第 {round} 轮"));
                    out.wrong.push(wrong(e));
                    return out;
                }
            };
            trail.update(state.as_bytes());
        }
        let view = view(shot.step, if job.rounds { round } else { 0 });
        let mut seen = Seen { round, ..Seen::default() };
        let drawn = ctx.call(lab, "draw", &[&state, &view]).and_then(|svg| Ok((svg, ctx.call(lab, "rehearse", &[&state, &view])?)));
        match drawn {
            Ok((frame, under)) => {
                match svg::check(&frame) {
                    Ok(read) => {
                        seen.marks = read.marks.into_iter().collect();
                        seen.sets = read.sets.into_iter().collect();
                        seen.drags = read.drags.into_iter().collect();
                    }
                    Err(list) => out.wrong.extend(list.into_iter().map(|message| Wrong { line: 0, message })),
                }
                let mut picture = Sha256::new();
                picture.update(frame.as_bytes());
                picture.update([0]);
                picture.update(under.as_bytes());
                seen.picture = hex(picture);
            }
            Err(e) => out.wrong.push(wrong(e)),
        }
        if !look.wants.is_empty() {
            let json: Json = serde_json::from_str(&state).unwrap_or(Json::Null);
            seen.found = look.wants.iter().map(|path| (path.clone(), find(&json, path))).collect::<BTreeMap<_, _>>();
        }
        out.seen.push(seen);
        out.trail.push(hex(trail.clone()));
    }
    out
}

/// 拿来比的文字最长多少字节
const TEXT: usize = 8 * 1024;

/// 照 `a.b.0` 取一个值，`-1` 是数组最后一个
fn find(state: &Json, path: &str) -> Found {
    let mut at = state;
    let mut walked = String::from("state");
    for part in path.split('.') {
        let next = match at {
            Json::Array(list) => part.parse::<i64>().ok()
                .and_then(|i| usize::try_from(if i < 0 { i + list.len() as i64 } else { i }).ok()).and_then(|i| list.get(i)),
            Json::Object(map) => map.get(part),
            _ => None,
        };
        let Some(next) = next else {
            let has = match at {
                Json::Array(list) => format!("是 {} 个的数组", list.len()),
                Json::Object(map) => format!("下有 {}", map.keys().take(12).cloned().collect::<Vec<_>>().join("、")),
                _ => "下面没有东西".into(),
            };
            return Found::Missing(format!("没有这一项（{walked} {has}）"));
        };
        walked = if walked == "state" { part.into() } else { format!("{walked}.{part}") };
        at = next;
    }
    match at {
        Json::Number(n) => Found::Num(n.as_f64().unwrap_or(f64::NAN)),
        Json::Bool(b) => Found::Bool(*b),
        Json::String(s) if s.len() > TEXT => Found::Other(format!("超过 {} KB 的文字", TEXT / 1024)),
        Json::String(s) => Found::Text(s.clone()),
        Json::Null => Found::Null,
        Json::Array(list) => match list.iter().map(Json::as_f64).collect::<Option<Vec<_>>>() {
            Some(numbers) => match numbers.iter().sum::<f64>() {
                total if total.is_finite() => Found::Numbers(numbers.len(), total),
                _ => Found::Other("一组数，合计大得算不出".into()),
            },
            None => Found::Other("数组，里面不全是数".into()),
        },
        Json::Object(_) => Found::Other("对象".into()),
    }
}

/// 跑两遍：第二遍换一个新上下文、倒着跑。藏着上一次的东西、看先后的，两遍就对不上
fn work(job: &Job, mouth: &Mouth) {
    mouth.say(&Said::Start(None));
    let first = match load(job) {
        Ok(on) => on,
        Err(list) => return mouth.say(&Said::Broken(list)),
    };
    let mut before: HashMap<usize, (Vec<String>, Vec<String>)> = HashMap::new();
    for (i, shot) in job.shots.iter().enumerate() {
        mouth.say(&Said::Start(Some(i)));
        let ran = shoot(&first, job, shot);
        if ran.wrong.is_empty() {
            before.insert(i, (ran.trail, ran.seen.iter().map(|s| s.picture.clone()).collect()));
        }
        mouth.say(&Said::Done { shot: i, seen: ran.seen, wrong: ran.wrong });
    }
    drop(first);
    mouth.say(&Said::Start(None));
    let second = match load(job) {
        Ok(on) => on,
        Err(list) => return mouth.say(&Said::Broken(list)),
    };
    for (i, shot) in job.shots.iter().enumerate().rev() {
        let Some((trail, pictures)) = before.get(&i) else { continue };
        mouth.say(&Said::Start(Some(i)));
        let again = shoot(&second, job, shot);
        let what = if again.trail != *trail {
            "算的结果"
        } else if !again.seen.iter().map(|s| &s.picture).eq(pictures) {
            "画面"
        } else {
            continue;
        };
        let message = format!("同一组参数两次{what}不一样：函数外面留着会变的东西，每次都要从参数和 state 重新算");
        mouth.say(&Said::Done { shot: i, seen: Vec::new(), wrong: vec![Wrong { line: 0, message }] });
    }
    mouth.say(&Said::End);
}

/// 测试里的子进程入口：`check::command` 让测试程序单跑这一条
#[cfg(test)]
#[test]
#[ignore = "只由检查器自己起"]
fn entry() {
    main();
}
