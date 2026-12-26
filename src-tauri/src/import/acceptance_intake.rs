//! 2.0.0 第 17 期的真跑（默认忽略；联网、花一点钱，算进 2.0.0 的上限）。
//!
//! 和 App 的后台线程走同一个 `intake::step`：真的联网（doi.org、arXiv、Crossref、Open Library，不带联系邮箱）、
//! 「导入文献库」那一格的模型是 Haiku（站主 12-06 定），读真的 PDF 前两页（没字的本机识别）。最后对这一批跑一次 `pith_library_complete` 的提议。
//! 3.4.0 第 5 期起也走 search：OpenAlex（按 DOI 取单篇、按题名搜；密钥文件里有 OpenAlex 的才搜）和付费联网搜（照 App 的
//! `web::kit(real).billed_as("intake")`，密钥文件里交了哪几家用哪几家）。每做一步打印这一行到了哪一步、这一步花了多少（Pith 用量账）、
//! 调了几次 OpenAlex；最后每一行走过的步和合计。
//! 数据目录 `PITH_ACCEPT_DIR`（测试目录），PDF 从 `PITH_INTAKE_FILES` 那个文件夹往下找。
//!
//! ```bash
//! PITH_API_KEY_FILE=<名字=密钥 的文件> PITH_ACCEPT_DIR=local/runs/2.0.0-17/data PITH_INTAKE_FILES=local/samples/intake/资料 \
//! cargo test -p pith real_intake_acceptance -- --ignored --nocapture
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::intake::{self, Deps};
use crate::AppState;
use crate::gateway::Model;
use crate::gateway::catalog;
use crate::gateway::http::{Credential, HttpModel};
use crate::gateway::meter::Meter;
use crate::metadata::net::{Http, Pacer, Ureq};
use crate::paths::DataPaths;

fn path_of(var: &str) -> PathBuf {
    let p = PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("要设 {var}")));
    if p.is_absolute() { p } else { Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(p) }
}

fn pdfs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut es: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
    es.sort();
    for p in es {
        if p.is_dir() {
            pdfs(&p, out);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            out.push(p);
        }
    }
}

/// 真的 OpenAlex：引擎的 `Ureq`、这个目录的引擎账本，数调了几次
struct AccOpenAlex {
    key: Option<String>,
    transport: Counted,
    root: PathBuf,
}

struct Counted(engine_web::Ureq, AtomicUsize);

impl engine_web::Transport for Counted {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<std::net::IpAddr>, engine_web::Error> {
        self.0.resolve(host, port)
    }
    fn send(&self, req: &engine_web::transport::Request, cancel: &engine_web::engine_core::Cancel) -> Result<engine_web::transport::Response, engine_web::Error> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.send(req, cancel)
    }
}

impl crate::metadata::openalex::OpenAlexEnv for AccOpenAlex {
    fn key(&self) -> Option<String> {
        self.key.clone()
    }
    fn transport(&self) -> &dyn engine_web::Transport {
        &self.transport
    }
    fn ledger(&self) -> engine_web::engine_core::spend::Ledger {
        crate::net::ledger(&self.root)
    }
}

/// 付费搜索的密钥：从 `PITH_API_KEY_FILE` 那个文件里按形状认（和对话的真跑一样）
struct AccKeys(String);

impl engine_web::engine_core::call::Keys for AccKeys {
    fn get(&self, name: &str) -> Option<engine_web::engine_core::call::Zeroizing<String>> {
        use crate::agent::secret::ApiKey;
        let k = ApiKey::WEB.into_iter().chain([ApiKey::Deepseek]).find(|k| k.service() == name)?;
        k.find_in(&self.0).map(engine_web::engine_core::call::Zeroizing::new)
    }
    fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

/// Pith 用量账里（不算模拟的）一共花了多少
fn spent(root: &Path) -> f64 {
    crate::agent::usage::Ledger::new(root).all().unwrap_or_default().iter().filter(|c| !c.mock).map(|c| c.cost_usd).sum()
}

#[test]
#[ignore = "真跑：联网、花钱"]
fn real_intake_acceptance() {
    let root = path_of("PITH_ACCEPT_DIR");
    std::fs::create_dir_all(&root).unwrap();
    let state = AppState::init(DataPaths::new(root.clone()));
    assert!(state.startup_error().is_none(), "{:?}", state.startup_error());
    let keys = std::fs::read_to_string(path_of("PITH_API_KEY_FILE")).expect("要设 PITH_API_KEY_FILE");
    state.with_db(|c| crate::metadata::put_setting(c, "metadata.enabled", Some("1"))).unwrap();

    let mut files = Vec::new();
    pdfs(&path_of("PITH_INTAKE_FILES"), &mut files);
    let paths: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
    let home = std::env::var("HOME").map(PathBuf::from).unwrap();
    let now = crate::text::now_iso();
    let mut uids = state.with_db(|c| intake::add_paths(c, &paths, &home, &state.paths.root, &now)).unwrap();
    // 贴的标识：和拖进来的 PDF 同一篇的 arXiv 号（应当并进那条）、一个 DOI、一个 ISBN
    uids.extend(state.with_db(|c| intake::add_text(c, "arXiv:1706.03762\n10.1038/nature14539\n9780262035613", &now)).unwrap());
    println!("进队列 {} 行（PDF {} 份）", uids.len(), files.len());

    let small = match std::env::var("PITH_ACCEPT_PROVIDER").as_deref() {
        Ok("deepseek") => "deepseek/deepseek-flash",
        Ok("openai") => "openai/gpt-6-luna",
        _ => "anthropic/claude-haiku-5-5",
    };
    let pick = catalog::model(small).unwrap().settle(true, Some("high"));
    let which = crate::gateway::keys::key_of(pick.model.provider);
    let key = which.find_in(&keys).expect("密钥文件里没有这一家的");
    let make = || -> Result<(Box<dyn Model>, Meter), String> {
        let m: Box<dyn Model> = Box::new(HttpModel::new(pick.model, Credential::Key(key.clone())));
        Ok((m, Meter::new(&root, 5.0)))
    };
    let http: Arc<dyn Http> = Arc::new(Ureq::new(None));
    let read = |p: &Path| crate::import::intake::identify::read_first_pages(p);
    let clock = intake::now_secs;
    let cancel = AtomicBool::new(false);
    let oa = AccOpenAlex { key: crate::agent::secret::ApiKey::Openalex.find_in(&keys), transport: Counted(engine_web::Ureq, AtomicUsize::new(0)), root: root.clone() };
    println!("OpenAlex 密钥：{}", if oa.key.is_some() { "有" } else { "没有（不搜 OpenAlex）" });
    let web = crate::web::kit(&crate::web::Setup {
        root: &root,
        real: true,
        conversation: None,
        seen: Vec::new(),
        keys: Some(Arc::new(AccKeys(keys.clone()))),
        approve: None,
        any_url: true,
    })
    .billed_as(crate::import::intake::identify::PURPOSE);
    let ready = || true;
    let deps = Deps { home: &home, http: http.as_ref(), openalex: Some(&oa), web: Some(&web), make_model: &make, read_pages: &read, read_embedded: &intake::embedded::read, now: &clock, cancel: &cancel, keys_ready: &ready };
    let mut pacer = Pacer::default();
    let started = std::time::Instant::now();
    // 每一行走过的步（做完这一步以后在哪）、花了多少、调了几次 OpenAlex
    let mut trail: BTreeMap<String, (Vec<String>, f64, usize)> = BTreeMap::new();
    for _ in 0..500 {
        let (before_usd, before_oa) = (spent(&root), oa.transport.1.load(Ordering::SeqCst));
        match intake::step(&state, &deps, &mut pacer).unwrap() {
            Some((uid, _)) => {
                let r = state.with_db(|c| intake::row(c, &uid)).unwrap();
                let (usd, calls) = (spent(&root) - before_usd, oa.transport.1.load(Ordering::SeqCst) - before_oa);
                let t = trail.entry(uid).or_default();
                t.0.push(format!("{}{}", r.step, if r.status == "needs_you" { format!("({})", r.reason.clone().unwrap_or_default()) } else { String::new() }));
                t.1 += usd;
                t.2 += calls;
                println!("  {:>3} 秒  {}  → {} {:?}  +${usd:.4}  OpenAlex +{calls}  {}", started.elapsed().as_secs(), r.label, r.step, r.status, r.title.clone().unwrap_or_default());
            }
            None => break,
        }
    }

    println!("\n== 每一行走过的步");
    for uid in &uids {
        let r = state.with_db(|c| intake::row(c, uid)).unwrap();
        let (steps, usd, calls) = trail.get(uid).cloned().unwrap_or_default();
        println!("- {}：{}  共 ${usd:.4}，OpenAlex {calls} 次", r.label, steps.join(" → "));
    }

    println!("\n== 结果");
    for uid in &uids {
        let r = state.with_db(|c| intake::row(c, uid)).unwrap();
        println!("- {}：{:?} {:?} {}", r.label, r.status, r.reason, r.error.clone().unwrap_or_default());
        if let Some(id) = r.item_id {
            let d = state.with_db(|c| crate::library::item_get(c, id)).unwrap();
            let who: Vec<String> = d.creators.iter().take(3).map(|c| format!("{:?}", c)).collect();
            println!("    [{id}] {} · {} · {} · DOI {}", d.title.unwrap_or_default(), d.year.map(|y| y.to_string()).unwrap_or_default(), d.container_title.unwrap_or_default(), d.doi.unwrap_or_default());
            println!("    作者 {}", who.join("；"));
            let src = state.with_db(|c| crate::edit::sources(c, id)).unwrap();
            println!("    来源 {}", src.iter().map(|(f, (s, d))| format!("{f}={s}{}", d.as_ref().map(|d| format!("({d})")).unwrap_or_default())).collect::<Vec<_>>().join(" "));
        }
    }

    // 「把这批补全」：只看提议，不写
    match super::complete::plan(&state, &[], &|| false) {
        Ok(ps) => {
            println!("\n== pith_library_complete 的提议 {} 项", ps.len());
            for p in ps {
                println!("- [{}] {}：{} → {}（{}）", p.item, p.field, p.before.unwrap_or_default(), p.after.unwrap_or_default(), p.by);
            }
        }
        Err(e) => println!("\n== pith_library_complete：{e}"),
    }

    let ledger = crate::agent::usage::Ledger::new(&root).all().unwrap();
    let spent: f64 = ledger.iter().filter(|c| !c.mock).map(|c| c.cost_usd).sum();
    println!("\n用了 {} 秒；这个目录的账本一共 ${spent:.4}（{} 次模型调用）", started.elapsed().as_secs(), ledger.iter().filter(|c| !c.mock).count());
}
