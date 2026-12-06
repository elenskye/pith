//! 2.0.0 第 17 期的真跑（默认忽略；联网、花一点钱，算进 2.0.0 的上限，`decisions/0070`）。
//!
//! 和 App 的后台线程走同一个 `intake::step`：真的联网（doi.org、arXiv、Crossref、Open Library，不带联系邮箱）、
//! 「导入文献库」那一格的模型是 Haiku（站主 12-06 定），读真的 PDF 前两页（没字的本机识别）。最后对这一批跑一次 `library_complete` 的提议。
//! 数据目录 `PITH_ACCEPT_DIR`（测试目录），PDF 从 `PITH_INTAKE_FILES` 那个文件夹往下找。
//!
//! ```bash
//! PITH_API_KEY_FILE=<名字=密钥 的文件> PITH_ACCEPT_DIR=local/acceptance-2.0.0-17/data PITH_INTAKE_FILES=local/import-1.3.0/资料 \
//! cargo test -p pith real_intake_acceptance -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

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

    let pick = catalog::model("anthropic/claude-haiku-5-5").unwrap().settle(true, Some("high"));
    let which = crate::gateway::keys::key_of(pick.model.provider).unwrap();
    let key = which.find_in(&keys).expect("密钥文件里没有 Anthropic 的");
    let prices = crate::research::keys::settings(&state).prices;
    let make = || -> Result<(Box<dyn Model>, Meter), String> {
        let m: Box<dyn Model> = Box::new(HttpModel::new(pick.model, Credential::Key(key.clone()), None).map_err(|e| e.to_string())?);
        Ok((m, Meter::new(&root, 5.0, prices.clone())))
    };
    let http: Arc<dyn Http> = Arc::new(Ureq::new(None));
    let read = |p: &Path| crate::kb::to_library::read_first_pages(p);
    let clock = intake::now_secs;
    let cancel = AtomicBool::new(false);
    let deps = Deps { http: http.as_ref(), make_model: &make, read_pages: &read, now: &clock, cancel: &cancel };
    let mut pacer = Pacer::default();
    let started = std::time::Instant::now();
    for _ in 0..500 {
        match intake::step(&state, &deps, &mut pacer).unwrap() {
            Some((uid, _)) => {
                let r = state.with_db(|c| intake::row(c, &uid)).unwrap();
                println!("  {:>3} 秒  {}  {:?}  {}", started.elapsed().as_secs(), r.label, r.status, r.title.clone().unwrap_or_default());
            }
            None => break,
        }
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
            println!("\n== library_complete 的提议 {} 项", ps.len());
            for p in ps {
                println!("- [{}] {}：{} → {}（{}）", p.item, p.field, p.before.unwrap_or_default(), p.after.unwrap_or_default(), p.by);
            }
        }
        Err(e) => println!("\n== library_complete：{e}"),
    }

    let ledger = crate::agent::usage::Ledger::new(&root).all().unwrap();
    let spent: f64 = ledger.iter().filter(|c| !c.mock).map(|c| c.cost_usd).sum();
    println!("\n用了 {} 秒；这个目录的账本一共 ${spent:.4}（{} 次模型调用）", started.elapsed().as_secs(), ledger.iter().filter(|c| !c.mock).count());
}
